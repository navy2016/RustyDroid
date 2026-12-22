//! APK 中的静态 PNG 资源。像素使用 Android `getPixel` 的非预乘 ARGB 表示。

use crate::{zip::crc32, RdError, RdResult};
use flate2::{Decompress, FlushDecompress, Status};

pub const MAX_FILE_BYTES: usize = 4 * 1024 * 1024;
const MAX_PIXELS: usize = 1024 * 1024;
const SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";

#[derive(Clone, Debug)]
pub struct Image {
    pub width: usize,
    pub height: usize,
    pub argb: Vec<u32>,
}

// 编译后 Android Nine-Patch（`.9.png`）图像及 `npTc` chunk 中的内容内边距（left, top, right, bottom）。
#[derive(Clone, Debug)]
pub struct NinePatch {
    pub image: Image,
    pub padding: [i32; 4],
}

fn invalid(reason: &str) -> RdError {
    RdError::invalid_format(format!("PNG: {reason}"))
}

fn unsupported(reason: &str) -> RdError {
    let message = format!("PNG: {reason}");
    RdError::new("NOT_IMPLEMENTED", message, crate::MODULE_ID)
}

fn chunk<'a>(input: &mut &'a [u8]) -> RdResult<(&'a [u8], &'a [u8])> {
    let bytes = *input;
    let Some((length, rest)) = bytes.split_first_chunk::<4>() else {
        return Err(invalid("missing chunk length"));
    };
    let len = u32::from_be_bytes(*length) as usize;
    if rest.len() < 8 || len > rest.len() - 8 {
        return Err(invalid("truncated chunk"));
    }
    let (body, tail) = rest.split_at(4 + len);
    let (checksum, next) = tail.split_at(4);
    let (kind, data) = body.split_at(4);
    let valid_type = kind.iter().all(u8::is_ascii_alphabetic) && kind[2].is_ascii_uppercase();
    if checksum != crc32(body).to_be_bytes() || !valid_type {
        return Err(invalid("bad chunk type or CRC"));
    }
    *input = next;
    Ok((kind, data))
}

fn paeth(a: u8, b: u8, c: u8) -> u8 {
    let p = i32::from(a) + i32::from(b) - i32::from(c);
    let da = (p - i32::from(a)).abs();
    let db = (p - i32::from(b)).abs();
    let dc = (p - i32::from(c)).abs();
    if da <= db && da <= dc {
        a
    } else if db <= dc {
        b
    } else {
        c
    }
}

fn unfilter(row: &mut [u8], prev: &[u8], step: usize, filter: u8) -> RdResult<()> {
    for i in 0..row.len() {
        let left = if i >= step { row[i - step] } else { 0 };
        let up = prev[i];
        let prediction = match filter {
            0 => 0,
            1 => left,
            2 => up,
            3 => left.midpoint(up),
            4 => paeth(left, up, if i >= step { prev[i - step] } else { 0 }),
            _ => return Err(invalid("invalid scanline filter")),
        };
        row[i] = row[i].wrapping_add(prediction);
    }
    Ok(())
}

pub fn decode(bytes: &[u8]) -> RdResult<Image> {
    let (image, nine_patch) = decode_inner(bytes, false)?;
    if nine_patch.is_some() {
        return Err(unsupported("animation or nine-patch"));
    }
    Ok(image)
}

pub fn decode_nine_patch(bytes: &[u8]) -> RdResult<NinePatch> {
    let (image, padding) = decode_inner(bytes, true)?;
    Ok(NinePatch {
        image,
        padding: padding.unwrap_or([0; 4]),
    })
}

fn parse_nptc(data: &[u8]) -> RdResult<[i32; 4]> {
    if data.len() < 32 {
        return Err(invalid("truncated npTc chunk"));
    }
    let nx = usize::from(data[1]);
    let ny = usize::from(data[2]);
    let nc = usize::from(data[3]);
    let expected = 32usize
        .checked_add(nx.saturating_add(ny).saturating_add(nc).saturating_mul(4))
        .ok_or_else(|| invalid("npTc chunk size overflow"))?;
    if data.len() != expected {
        return Err(invalid("invalid npTc chunk length"));
    }
    let left = i32::from_be_bytes([data[12], data[13], data[14], data[15]]).max(0);
    let right = i32::from_be_bytes([data[16], data[17], data[18], data[19]]).max(0);
    let top = i32::from_be_bytes([data[20], data[21], data[22], data[23]]).max(0);
    let bottom = i32::from_be_bytes([data[24], data[25], data[26], data[27]]).max(0);
    Ok([left, top, right, bottom])
}

fn decode_inner(bytes: &[u8], allow_nine_patch: bool) -> RdResult<(Image, Option<[i32; 4]>)> {
    if bytes.len() > MAX_FILE_BYTES {
        return Err(invalid("input exceeds budget"));
    }
    let mut input = bytes
        .strip_prefix(SIGNATURE)
        .ok_or_else(|| invalid("signature"))?;
    let (kind, header) = chunk(&mut input)?;
    if kind != b"IHDR" || header.len() != 13 {
        return Err(invalid("expected IHDR"));
    }
    let width = u32::from_be_bytes([header[0], header[1], header[2], header[3]]) as usize;
    let height = u32::from_be_bytes([header[4], header[5], header[6], header[7]]) as usize;
    let valid = 1..=4096;
    if !valid.contains(&width) || !valid.contains(&height) || width * height > MAX_PIXELS {
        return Err(invalid("dimensions exceed budget"));
    }
    let depth = header[8] as usize;
    let color = header[9];
    if header[10..] != [0, 0, 0] {
        return Err(unsupported("compression, filter method or interlacing"));
    }
    let channels = match (color, depth) {
        (0, 8) | (3, 1 | 2 | 4 | 8) => 1,
        (2, 8) => 3,
        (4, 8) => 2,
        (6, 8) => 4,
        _ => return Err(unsupported("color type or bit depth")),
    };
    let mut palette: &[u8] = &[];
    let mut alpha: &[u8] = &[];
    let mut nine_patch_padding: Option<[i32; 4]> = None;
    let mut compressed = Vec::new();
    let mut started = false;
    let mut ended = false;
    loop {
        let (kind, data) = chunk(&mut input)?;
        if started && kind != b"IDAT" {
            ended = true;
        }
        match kind {
            b"PLTE" if !started && palette.is_empty() && alpha.is_empty() => {
                if matches!(color, 0 | 4) || data.is_empty() || !data.len().is_multiple_of(3) {
                    return Err(invalid("invalid PLTE"));
                }
                if data.len() > 768 || (color == 3 && data.len() / 3 > 1 << depth) {
                    return Err(invalid("palette exceeds bit depth"));
                }
                palette = data;
            }
            b"tRNS" if !started && alpha.is_empty() => {
                if color != 3 {
                    return Err(unsupported("non-indexed tRNS"));
                }
                if data.is_empty() || data.len() > palette.len() / 3 {
                    return Err(invalid("invalid palette alpha"));
                }
                alpha = data;
            }
            b"IDAT" if !ended => {
                started = true;
                compressed.extend_from_slice(data);
            }
            b"IEND" if data.is_empty() && input.is_empty() && started => break,
            b"IHDR" | b"PLTE" | b"tRNS" | b"IDAT" | b"IEND" => {
                return Err(invalid("misplaced or repeated chunk"));
            }
            b"acTL" => return Err(unsupported("animation or nine-patch")),
            b"npTc" => {
                if !allow_nine_patch {
                    return Err(unsupported("animation or nine-patch"));
                }
                if nine_patch_padding.is_some() {
                    return Err(invalid("repeated npTc chunk"));
                }
                nine_patch_padding = Some(parse_nptc(data)?);
            }
            _ if kind[0].is_ascii_uppercase() => return Err(unsupported("critical chunk")),
            _ => {}
        }
    }
    if color == 3 && palette.is_empty() {
        return Err(invalid("indexed image requires PLTE"));
    }
    let stride = (width * channels * depth).div_ceil(8);
    let expected = (stride + 1) * height;
    // 多留一个字节以区分刚好填满缓冲区和超过 IHDR 声明长度的流。
    let mut raw = vec![0; expected + 1];
    let mut decoder = Decompress::new(true);
    let status = decoder
        .decompress(&compressed, &mut raw, FlushDecompress::Finish)
        .map_err(|_| invalid("bad zlib stream"))?;
    if status != Status::StreamEnd
        || decoder.total_in() != compressed.len() as u64
        || decoder.total_out() != expected as u64
    {
        return Err(invalid("unexpected zlib length"));
    }
    let mut argb = Vec::with_capacity(width * height);
    let mut prev = vec![0; stride];
    for line in raw[..expected].chunks_exact_mut(stride + 1) {
        let (filter, row) = line.split_at_mut(1);
        unfilter(row, &prev, channels, filter[0])?;
        for x in 0..width {
            let p = if color == 3 {
                // 打包索引从高位开始，每行末尾的填充位不属于下一行。
                let bit = x * depth;
                let shift = 8 - depth - bit % 8;
                let idx = (row[bit / 8] as usize >> shift) & ((1 << depth) - 1);
                let rgb = palette
                    .get(idx * 3..idx * 3 + 3)
                    .ok_or_else(|| invalid("palette index out of bounds"))?;
                let a = alpha.get(idx).copied().unwrap_or(255);
                [a, rgb[0], rgb[1], rgb[2]]
            } else {
                let px = &row[x * channels..];
                match color {
                    0 => [255, px[0], px[0], px[0]],
                    2 => [255, px[0], px[1], px[2]],
                    4 => [px[1], px[0], px[0], px[0]],
                    _ => [px[3], px[0], px[1], px[2]],
                }
            };
            argb.push(u32::from_be_bytes(p));
        }
        prev.copy_from_slice(row);
    }
    Ok((
        Image {
            width,
            height,
            argb,
        },
        nine_patch_padding,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::{write::ZlibEncoder, Compression};
    use std::io::Write;

    fn append(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
        out.extend((data.len() as u32).to_be_bytes());
        let start = out.len();
        out.extend(kind);
        out.extend(data);
        out.extend(crc32(&out[start..]).to_be_bytes());
    }

    fn image(width: u32, height: u32, depth: u8, color: u8, rows: &[u8]) -> Vec<u8> {
        let mut png = SIGNATURE.to_vec();
        let mut header = width.to_be_bytes().to_vec();
        header.extend(height.to_be_bytes());
        header.extend([depth, color, 0, 0, 0]);
        append(&mut png, b"IHDR", &header);
        if color == 3 {
            append(&mut png, b"PLTE", &[255, 0, 0, 0, 0, 255]);
            append(&mut png, b"tRNS", &[128]);
        }
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::fast());
        encoder.write_all(rows).unwrap();
        let z = encoder.finish().unwrap();
        append(&mut png, b"IDAT", &z[..2]);
        append(&mut png, b"IDAT", &z[2..]);
        append(&mut png, b"IEND", &[]);
        png
    }

    #[test]
    fn indexed_alpha_padding_and_multiple_idat() {
        let red = 0x80ff_0000u32;
        let blue = 0xff00_00ffu32;
        for depth in [1, 2, 4, 8] {
            let rows: &[u8] = match depth {
                1 => &[0, 0x5f, 0, 0xbf],
                2 => &[0, 0x13, 0, 0x47],
                4 => &[0, 0x01, 0x0f, 0, 0x10, 0x1f],
                _ => &[0, 0, 1, 0, 0, 1, 0, 1],
            };
            let result = decode(&image(3, 2, depth, 3, rows)).unwrap();
            assert_eq!(result.argb, [red, blue, red, blue, red, blue]);
        }
    }

    #[test]
    fn filters_use_reconstructed_bytes_and_wrap() {
        let rows = [0, 240, 3, 1, 250, 11, 2, 12, 7, 3, 10, 8, 4, 1, 2];
        let result = decode(&image(2, 5, 8, 0, &rows)).unwrap();
        let gray: Vec<_> = result.argb.iter().map(|&p| p as u8).collect();
        assert_eq!(gray, [240, 3, 250, 5, 6, 12, 13, 20, 14, 22]);
        let rgba = [1, 1, 2, 3, 4, 5, 6, 7, 8];
        let result = decode(&image(2, 1, 8, 6, &rgba)).unwrap();
        assert_eq!(result.argb, [0x0401_0203, 0x0c06_080a]);
        let result = decode(&image(1, 1, 8, 2, &[0, 1, 2, 3])).unwrap();
        assert_eq!(result.argb, [0xff01_0203u32]);
        let result = decode(&image(1, 1, 8, 4, &[0, 25, 200])).unwrap();
        assert_eq!(result.argb, [0xc819_1919u32]);
    }

    #[test]
    fn rejects_invalid_indices_lengths_filters_and_crc() {
        for rows in [&[0, 2][..], &[0], &[0, 1, 1], &[5, 1]] {
            assert!(decode(&image(1, 1, 8, 3, rows)).is_err());
        }
        assert!(decode(&image(4096, 4096, 8, 6, &[])).is_err());
        assert!(decode(&image(0, 1, 8, 6, &[])).is_err());
        let mut png = image(1, 1, 8, 3, &[0, 1]);
        for n in 0..png.len() {
            assert!(decode(&png[..n]).is_err());
        }
        png[20] ^= 1;
        assert!(decode(&png).is_err());
    }

    #[test]
    fn nine_patch_chunk_decodes_padding_and_stays_rejected_by_static_decode() {
        let mut png = SIGNATURE.to_vec();
        let mut header = 2u32.to_be_bytes().to_vec();
        header.extend(2u32.to_be_bytes());
        header.extend([8, 4, 0, 0, 0]);
        append(&mut png, b"IHDR", &header);
        let mut nptc = vec![0u8; 32 + (2 + 2 + 1) * 4];
        nptc[1] = 2;
        nptc[2] = 2;
        nptc[3] = 1;
        nptc[12..16].copy_from_slice(&4i32.to_be_bytes());
        nptc[16..20].copy_from_slice(&5i32.to_be_bytes());
        nptc[20..24].copy_from_slice(&6i32.to_be_bytes());
        nptc[24..28].copy_from_slice(&7i32.to_be_bytes());
        append(&mut png, b"npTc", &nptc);
        let rows = [0, 10, 200, 20, 255, 0, 30, 128, 40, 255];
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::fast());
        encoder.write_all(&rows).unwrap();
        append(&mut png, b"IDAT", &encoder.finish().unwrap());
        append(&mut png, b"IEND", &[]);

        assert!(decode(&png).is_err());
        let np = decode_nine_patch(&png).unwrap();
        assert_eq!(np.padding, [4, 6, 5, 7]);
        assert_eq!((np.image.width, np.image.height), (2, 2));
        assert_eq!(np.image.argb[0], 0xc80a_0a0a);
    }
}
