use super::{exc, Gfx, OpK};
use crate::heap::Heap;
use crate::{ObjRef, Value, VmExit};
use rd_apk::png::Image;
use std::sync::Arc;

pub(crate) struct Pixels {
    pub(super) image: Arc<Image>,
    pub(super) generation: u64,
    writable: bool,
}

impl Gfx {
    pub(super) fn immutable(&self, bitmap: ObjRef) -> bool {
        self.images.get(&bitmap).is_some_and(|p| !p.writable)
    }

    pub(super) fn insert_image(&mut self, bitmap: ObjRef, image: Arc<Image>, writable: bool) {
        self.pixel_epoch = self.pixel_epoch.wrapping_add(1);
        let pixels = Pixels {
            image,
            generation: self.pixel_epoch,
            writable,
        };
        self.images.insert(bitmap, pixels);
    }

    // 按首次写入分配，未写入的大画布仍只记录绘制命令。完整覆盖才可丢弃旧命令。
    fn writable_pixels(&mut self, bitmap: ObjRef, full: bool) -> Result<&mut [u32], VmExit> {
        let Some(super::G::Bitmap(w, h, ops)) = self.objs.get(&bitmap) else {
            return Err(crate::err::vm_error("VM_TYPE_ERROR", "expected Bitmap").into());
        };
        let (width, height) = (*w as usize, *h as usize);
        let bounds = [0.0, 0.0, *w as f32, *h as f32];
        let fill = if full || ops.is_empty() {
            None
        } else {
            let unsupported = || crate::err::not_implemented("partial write over Canvas");
            let [op] = ops.as_slice() else {
                return Err(unsupported().into());
            };
            let covers = op.m == super::ID && op.alpha == 1.0 && op.clip == bounds;
            match &op.k {
                OpK::Color(c) if covers && c >> 24 == 255 => Some(*c),
                _ => return Err(unsupported().into()),
            }
        };
        if !self.images.contains_key(&bitmap) {
            let count = width.saturating_mul(height);
            if count > 1_048_576 {
                return Err(exc("Ljava/lang/OutOfMemoryError;", "bitmap pixel limit"));
            }
            self.check_image_budget(count)?;
            let image = Image {
                width,
                height,
                argb: vec![0; count],
            };
            self.insert_image(bitmap, Arc::new(image), true);
        }
        if let Some(super::G::Bitmap(_, _, ops)) = self.objs.get_mut(&bitmap) {
            ops.clear();
        }
        self.pixel_epoch = self.pixel_epoch.wrapping_add(1);
        if self.pixel_epoch as u32 == bitmap {
            self.pixel_epoch = self.pixel_epoch.wrapping_add(1);
        }
        let generation = self.pixel_epoch;
        let Some(pixels) = self.images.get_mut(&bitmap) else {
            return Err(crate::err::vm_error("INVALID_STATE", "missing pixel store").into());
        };
        pixels.generation = generation;
        // 缩放和只读副本可能共享底图，按引用计费的像素预算已覆盖写时复制。
        let data = &mut Arc::make_mut(&mut pixels.image).argb;
        if let Some(color) = fill {
            data.fill(color);
        }
        Ok(data)
    }

    pub(super) fn set_pixel(&mut self, bitmap: ObjRef, args: &[Value]) -> Result<(), VmExit> {
        let [x, y, color] = args else {
            return Err(crate::err::vm_error("INVALID_ARG", "Bitmap.setPixel").into());
        };
        let (x, y, color) = (x.as_int()?, y.as_int()?, color.as_int()?);
        let (bitmap_width, bitmap_height) = match self.objs.get(&bitmap) {
            Some(super::G::Bitmap(w, h, _)) => (*w, *h),
            _ => return Err(crate::err::vm_error("VM_TYPE_ERROR", "expected Bitmap").into()),
        };
        if !(0..bitmap_width).contains(&x) || !(0..bitmap_height).contains(&y) {
            return Err(exc("Ljava/lang/IllegalArgumentException;", "pixel bounds"));
        }
        let index = y as usize * bitmap_width as usize + x as usize;
        let full = bitmap_width == 1 && bitmap_height == 1;
        self.writable_pixels(bitmap, full)?[index] = color as u32;
        Ok(())
    }

    pub(super) fn set_pixels(
        &mut self,
        bitmap: ObjRef,
        heap: &Heap,
        args: &[Value],
    ) -> Result<(), VmExit> {
        let [array, offset, stride, x, y, width, height] = args else {
            return Err(crate::err::vm_error("INVALID_ARG", "Bitmap.setPixels").into());
        };
        let (w, h) = match self.objs.get(&bitmap) {
            Some(super::G::Bitmap(w, h, _)) => (i64::from(*w), i64::from(*h)),
            _ => return Err(crate::err::vm_error("VM_TYPE_ERROR", "expected Bitmap").into()),
        };
        let (x, y) = (i64::from(x.as_int()?), i64::from(y.as_int()?));
        let width = i64::from(width.as_int()?);
        let height = i64::from(height.as_int()?);
        if width == 0 || height == 0 {
            return Ok(());
        }
        let offset = i64::from(offset.as_int()?);
        let stride = i64::from(stride.as_int()?);
        if x < 0
            || y < 0
            || width < 0
            || height < 0
            || x + width > w
            || y + height > h
            || stride.abs() < width
        {
            return Err(exc("Ljava/lang/IllegalArgumentException;", "pixel bounds"));
        }
        let Some(array) = array.as_ref()? else {
            return Err(exc("Ljava/lang/NullPointerException;", "pixels == null"));
        };
        if heap.class_of(array)? != "[I" {
            return Err(exc("Ljava/lang/ClassCastException;", "expected int[]"));
        }
        let (src, _) = heap.as_array_elems(array)?;
        // 允许负 stride。先检查首尾两行及所有要读取的值，失败时不改变原图。
        let last = offset + (height - 1) * stride;
        if offset.min(last) < 0 || offset.max(last) + width > src.len() as i64 {
            return Err(exc("Ljava/lang/ArrayIndexOutOfBoundsException;", "pixels"));
        }
        if w * h > 1_048_576 {
            return Err(exc("Ljava/lang/OutOfMemoryError;", "bitmap pixel limit"));
        }
        let rows = (0..height).map(|row| {
            let start = (offset + row * stride) as usize;
            let dest = ((y + row) * w + x) as usize;
            (dest, &src[start..start + width as usize])
        });
        for (_, line) in rows.clone() {
            for v in line {
                v.as_int()?;
            }
        }
        let data = self.writable_pixels(bitmap, width == w && height == h)?;
        for (start, line) in rows {
            for (dst, v) in data[start..].iter_mut().zip(line) {
                *dst = v.as_int()? as u32;
            }
        }
        Ok(())
    }

    pub(super) fn erase_pixels(&mut self, bitmap: ObjRef, color: u32) -> Result<(), VmExit> {
        self.writable_pixels(bitmap, true)?.fill(color);
        Ok(())
    }
}
