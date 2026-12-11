use std::io::{self, BufRead, Read};
use std::net::Ipv6Addr;

pub(super) const MAX_BODY: usize = 1024 * 1024;
pub(super) const MAX_HEADERS: usize = 64 * 1024;
const MAX_LINE: usize = 8192;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Url {
    pub scheme: String,
    pub host: String,
    pub port: Option<u16>,
    pub authority: String,
    pub path: String,
    pub query: Option<String>,
    pub fragment: Option<String>,
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

impl Url {
    pub fn parse(spec: &str) -> io::Result<Self> {
        if spec.len() > MAX_LINE
            || spec
                .bytes()
                .any(|b| !b.is_ascii() || b <= 32 || b == 127 || b == b'\\')
        {
            return Err(invalid("URL must be bounded, ASCII and percent-encoded"));
        }
        let (scheme, rest) = spec
            .split_once("://")
            .ok_or_else(|| invalid("URL has no scheme"))?;
        let scheme = scheme.to_ascii_lowercase();
        if !matches!(scheme.as_str(), "http" | "https") {
            return Err(invalid("unsupported URL scheme"));
        }
        let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        let authority = &rest[..end];
        if authority.is_empty() || authority.contains('@') {
            return Err(invalid(
                "URL requires a host; embedded credentials are unsupported",
            ));
        }
        let (host, port) = if let Some(bracketed) = authority.strip_prefix('[') {
            let (host, suffix) = bracketed
                .split_once(']')
                .ok_or_else(|| invalid("invalid IPv6 authority"))?;
            host.parse::<Ipv6Addr>()
                .map_err(|_| invalid("invalid IPv6 address"))?;
            let port = if suffix.is_empty() {
                None
            } else {
                Some(
                    suffix
                        .strip_prefix(':')
                        .ok_or_else(|| invalid("invalid port"))?,
                )
            };
            (host, port)
        } else {
            let (host, port) = authority
                .split_once(':')
                .map_or((authority, None), |(h, p)| (h, Some(p)));
            if host.is_empty()
                || host.len() > 253
                || !host
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.'))
            {
                return Err(invalid("invalid DNS host"));
            }
            (host, port)
        };
        let port = port
            .map(|port| {
                if port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) {
                    return Err(invalid("invalid URL port"));
                }
                port.parse::<u16>()
                    .map_err(|_| invalid("URL port is out of range"))
            })
            .transpose()?;
        let rest = &rest[end..];
        let (rest, fragment) = rest
            .split_once('#')
            .map_or((rest, None), |(r, f)| (r, Some(f.to_string())));
        let (path, query) = rest
            .split_once('?')
            .map_or((rest, None), |(p, q)| (p, Some(q.to_string())));
        for part in [
            path,
            query.as_deref().unwrap_or(""),
            fragment.as_deref().unwrap_or(""),
        ] {
            let bytes = part.as_bytes();
            for (index, byte) in bytes.iter().enumerate() {
                if *byte == b'%'
                    && (index + 2 >= bytes.len()
                        || !bytes[index + 1..index + 3]
                            .iter()
                            .all(u8::is_ascii_hexdigit))
                {
                    return Err(invalid("invalid percent escape"));
                }
            }
        }
        Ok(Self {
            scheme,
            host: host.to_ascii_lowercase(),
            port,
            authority: authority.to_string(),
            path: path.to_string(),
            query,
            fragment,
        })
    }

    pub fn effective_port(&self) -> u16 {
        self.port
            .unwrap_or(if self.scheme == "https" { 443 } else { 80 })
    }

    pub fn target(&self) -> String {
        let path = if self.path.is_empty() {
            "/"
        } else {
            &self.path
        };
        match &self.query {
            Some(query) => format!("{path}?{query}"),
            None => path.to_string(),
        }
    }

    pub fn spec(&self) -> String {
        let mut spec = format!("{}://{}{}", self.scheme, self.authority, self.path);
        if let Some(query) = &self.query {
            spec.push('?');
            spec.push_str(query);
        }
        if let Some(fragment) = &self.fragment {
            spec.push('#');
            spec.push_str(fragment);
        }
        spec
    }

    pub fn same_origin(&self, other: &Self) -> bool {
        self.scheme == other.scheme
            && self.host == other.host
            && self.effective_port() == other.effective_port()
    }

    pub fn redirect(&self, location: &str) -> io::Result<Self> {
        let absolute = if location.contains("://") {
            location.to_string()
        } else if location.starts_with("//") {
            format!("{}:{location}", self.scheme)
        } else {
            let base = format!("{}://{}", self.scheme, self.authority);
            if location.starts_with('/') {
                format!("{base}{location}")
            } else if location.starts_with('?') {
                format!("{base}{}{location}", self.path)
            } else if location.starts_with('#') || location.is_empty() {
                format!("{base}{}{location}", self.target())
            } else {
                let directory = self.path.rsplit_once('/').map_or("", |(parent, _)| parent);
                format!("{base}{directory}/{location}")
            }
        };
        let mut url = Self::parse(&absolute)?;
        let trailing =
            url.path.ends_with('/') || url.path.ends_with("/.") || url.path.ends_with("/..");
        let mut segments = Vec::new();
        for segment in url.path.split('/').skip(1) {
            match segment {
                "." => {}
                ".." => {
                    segments.pop();
                }
                _ => segments.push(segment),
            }
        }
        let mut path = format!("/{}", segments.join("/"));
        if trailing && !path.ends_with('/') {
            path.push('/');
        }
        url.path = path;
        Ok(url)
    }
}

pub(super) fn token(bytes: &[u8]) -> bool {
    !bytes.is_empty()
        && bytes
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(b))
}

pub(super) fn valid_header(name: &str, value: &str) -> bool {
    token(name.as_bytes()) && value.bytes().all(|b| b == b'\t' || (32..=126).contains(&b))
}

pub(super) fn request(
    url: &Url,
    method: &str,
    headers: &[(String, String)],
    body: &[u8],
    output: bool,
) -> io::Result<Vec<u8>> {
    if !matches!(
        method,
        "GET" | "HEAD" | "POST" | "PUT" | "DELETE" | "OPTIONS" | "PATCH"
    ) {
        return Err(invalid("unsupported HTTP method"));
    }
    if body.len() > MAX_BODY {
        return Err(invalid("HTTP request body exceeds 1 MiB"));
    }
    let mut head = format!(
        "{method} {} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n",
        url.target(),
        url.authority
    );
    for (name, value) in headers {
        if !valid_header(name, value) {
            return Err(invalid("invalid HTTP request header"));
        }
        if matches!(
            name.to_ascii_lowercase().as_str(),
            "host"
                | "connection"
                | "content-length"
                | "transfer-encoding"
                | "expect"
                | "proxy-authorization"
                | "trailer"
                | "upgrade"
        ) {
            return Err(invalid("HTTP framing header is managed by the runtime"));
        }
        head.push_str(name);
        head.push_str(": ");
        head.push_str(value);
        head.push_str("\r\n");
        if head.len() > MAX_HEADERS {
            return Err(invalid("HTTP request headers exceed 64 KiB"));
        }
    }
    if !headers
        .iter()
        .any(|(name, _)| name.eq_ignore_ascii_case("accept-encoding"))
    {
        head.push_str("Accept-Encoding: identity\r\n");
    }
    if output || !body.is_empty() {
        head.push_str(&format!("Content-Length: {}\r\n", body.len()));
    }
    head.push_str("\r\n");
    if head.len() > MAX_HEADERS {
        return Err(invalid("HTTP request headers exceed 64 KiB"));
    }
    let mut bytes = head.into_bytes();
    bytes.extend_from_slice(body);
    Ok(bytes)
}

#[derive(Debug)]
pub(super) struct Response {
    pub status_line: String,
    pub status: u16,
    pub reason: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Response {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .rev()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }
}

fn line<R: BufRead>(reader: &mut R, budget: &mut usize) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    let max = (*budget).min(MAX_LINE);
    let count = reader
        .take((max + 1) as u64)
        .read_until(b'\n', &mut bytes)?;
    if count == 0 {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    if count > max || !bytes.ends_with(b"\r\n") {
        return Err(invalid("invalid or oversized HTTP line"));
    }
    *budget -= count;
    bytes.truncate(bytes.len() - 2);
    Ok(bytes)
}

fn header(bytes: &[u8]) -> io::Result<(String, String)> {
    let split = bytes
        .iter()
        .position(|byte| *byte == b':')
        .ok_or_else(|| invalid("invalid HTTP header"))?;
    if !token(&bytes[..split])
        || bytes[split + 1..]
            .iter()
            .any(|b| *b < 32 && *b != b'\t' || *b == 127)
    {
        return Err(invalid("invalid HTTP header characters"));
    }
    let name =
        String::from_utf8(bytes[..split].to_vec()).map_err(|_| invalid("invalid header name"))?;
    let value: String = bytes[split + 1..].iter().map(|b| char::from(*b)).collect();
    Ok((name, value.trim_matches([' ', '\t']).to_string()))
}

pub(super) fn response<R: BufRead>(reader: &mut R, head_only: bool) -> io::Result<Response> {
    let mut budget = MAX_HEADERS;
    for _ in 0..9 {
        let status_line = line(reader, &mut budget)?;
        if status_line.iter().any(|b| !(32..=126).contains(b)) {
            return Err(invalid("invalid HTTP status line"));
        }
        let status_line =
            String::from_utf8(status_line).map_err(|_| invalid("invalid HTTP status line"))?;
        let mut parts = status_line.splitn(3, ' ');
        let version = parts.next().unwrap_or("");
        let code = parts.next().unwrap_or("");
        let reason = parts
            .next()
            .ok_or_else(|| invalid("invalid HTTP status line"))?
            .to_string();
        if !matches!(version, "HTTP/1.0" | "HTTP/1.1")
            || code.len() != 3
            || !code.bytes().all(|b| b.is_ascii_digit())
        {
            return Err(invalid("unsupported HTTP response status"));
        }
        let status: u16 = code
            .parse()
            .map_err(|_| invalid("invalid HTTP status code"))?;
        if !(100..=599).contains(&status) || status == 101 {
            return Err(invalid("HTTP upgrade or status unsupported"));
        }
        let mut headers = Vec::new();
        loop {
            let bytes = line(reader, &mut budget)?;
            if bytes.is_empty() {
                break;
            }
            if headers.len() >= 128 {
                return Err(invalid("too many HTTP headers"));
            }
            headers.push(header(&bytes)?);
        }
        if status < 200 {
            continue;
        }
        let mut lengths = headers
            .iter()
            .filter(|(name, _)| name.eq_ignore_ascii_case("content-length"));
        let content_length = if let Some((_, value)) = lengths.next() {
            if value.is_empty()
                || !value.bytes().all(|b| b.is_ascii_digit())
                || lengths.next().is_some()
            {
                return Err(invalid("ambiguous HTTP content length"));
            }
            Some(
                value
                    .parse::<u64>()
                    .map_err(|_| invalid("HTTP content length overflow"))?,
            )
        } else {
            None
        };
        let mut encodings = headers
            .iter()
            .filter(|(name, _)| name.eq_ignore_ascii_case("transfer-encoding"));
        let chunked = if let Some((_, value)) = encodings.next() {
            if content_length.is_some()
                || !value.eq_ignore_ascii_case("chunked")
                || encodings.next().is_some()
            {
                return Err(invalid("ambiguous or unsupported HTTP transfer encoding"));
            }
            true
        } else {
            false
        };
        let mut body = Vec::new();
        if !head_only && !matches!(status, 204 | 304) {
            if chunked {
                loop {
                    let size_line = line(reader, &mut budget)?;
                    if size_line.iter().any(|b| !(32..=126).contains(b)) {
                        return Err(invalid("invalid HTTP chunk extension"));
                    }
                    let size = size_line.split(|b| *b == b';').next().unwrap_or_default();
                    if size.is_empty() || size.len() > 16 || !size.iter().all(u8::is_ascii_hexdigit)
                    {
                        return Err(invalid("invalid HTTP chunk length"));
                    }
                    let size = u64::from_str_radix(
                        std::str::from_utf8(size).map_err(|_| invalid("invalid chunk"))?,
                        16,
                    )
                    .map_err(|_| invalid("HTTP chunk overflow"))?;
                    if size == 0 {
                        loop {
                            let trailer = line(reader, &mut budget)?;
                            if trailer.is_empty() {
                                break;
                            }
                            let (name, _) = header(&trailer)?;
                            if matches!(
                                name.to_ascii_lowercase().as_str(),
                                "content-length"
                                    | "transfer-encoding"
                                    | "host"
                                    | "connection"
                                    | "trailer"
                            ) {
                                return Err(invalid("forbidden HTTP trailer"));
                            }
                        }
                        break;
                    }
                    if size > (MAX_BODY - body.len()) as u64 {
                        return Err(invalid("HTTP response exceeds 1 MiB"));
                    }
                    let offset = body.len();
                    body.resize(offset + size as usize, 0);
                    reader.read_exact(&mut body[offset..])?;
                    let mut crlf = [0; 2];
                    reader.read_exact(&mut crlf)?;
                    if crlf != *b"\r\n" {
                        return Err(invalid("invalid chunk terminator"));
                    }
                }
            } else if let Some(length) = content_length {
                if length > MAX_BODY as u64 {
                    return Err(invalid("HTTP response exceeds 1 MiB"));
                }
                body.resize(length as usize, 0);
                reader.read_exact(&mut body)?;
            } else {
                reader.take((MAX_BODY + 1) as u64).read_to_end(&mut body)?;
                if body.len() > MAX_BODY {
                    return Err(invalid("HTTP response exceeds 1 MiB"));
                }
            }
        }
        return Ok(Response {
            status_line,
            status,
            reason,
            headers,
            body,
        });
    }
    Err(invalid("too many informational HTTP responses"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn url_validation_and_relative_redirects() {
        let url = Url::parse("https://[::1]:443/a/b?q=1#secret").unwrap();
        assert_eq!(url.host, "::1");
        assert_eq!(url.spec(), "https://[::1]:443/a/b?q=1#secret");
        assert_eq!(url.target(), "/a/b?q=1");
        assert_eq!(url.redirect("../c?q=2").unwrap().target(), "/c?q=2");
        assert_eq!(url.redirect("?x=3").unwrap().target(), "/a/b?x=3");
        assert!(!url.same_origin(&url.redirect("http://[::1]/").unwrap()));
        for spec in [
            "https://user:pass@host/",
            "http://h/\r\nx",
            "http://h/ a",
            "http://h:65536/",
            "http://[bad]/",
            "http://h/%q0",
            "http://h\\evil/",
        ] {
            assert!(Url::parse(spec).is_err(), "{spec:?}");
        }
    }

    #[test]
    fn request_framing_and_injection_rejection() {
        let url = Url::parse("http://localhost:80/test#fragment").unwrap();
        let bytes = request(&url, "POST", &[], b"abc", true).unwrap();
        let text = String::from_utf8(bytes).unwrap();
        assert!(text.starts_with("POST /test HTTP/1.1\r\nHost: localhost:80\r\n"));
        assert!(text.ends_with("Content-Length: 3\r\n\r\nabc"));
        for (name, value) in [
            ("X-Header", "a\r\nInjected: x"),
            ("Bad Name", "x"),
            ("Transfer-Encoding", "chunked"),
            ("Host", "evil"),
        ] {
            assert!(request(&url, "GET", &[(name.into(), value.into())], &[], false).is_err());
        }
        assert!(request(&url, "CONNECT", &[], &[], false).is_err());
    }

    #[test]
    fn length_chunked_eof_and_head_responses() {
        for bytes in [
            b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\nX-Test: yes\r\n\r\npong".as_slice(),
            b"HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2;foo=bar\r\npo\r\n2\r\nng\r\n0\r\nX-Trailer: ok\r\n\r\n",
            b"HTTP/1.0 200 OK\r\n\r\npong",
        ] {
            let result = response(&mut Cursor::new(bytes), false).unwrap();
            assert_eq!(result.status, 200);
            assert_eq!(result.body, b"pong");
        }
        let result = response(
            &mut Cursor::new(b"HTTP/1.1 200 OK\r\nContent-Length: 99999999\r\n\r\n"),
            true,
        )
        .unwrap();
        assert!(result.body.is_empty());
        assert_eq!(result.header("CONTENT-LENGTH"), Some("99999999"));
        assert_eq!(result.reason, "OK");
        assert_eq!(result.status_line, "HTTP/1.1 200 OK");
    }

    #[test]
    fn every_truncated_length_framed_response_fails() {
        let bytes = b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\npong";
        for length in 0..bytes.len() {
            assert!(
                response(&mut Cursor::new(&bytes[..length]), false).is_err(),
                "{length}"
            );
        }
    }

    #[test]
    fn reject_ambiguous_truncated_and_oversized_responses() {
        for bytes in [
            b"HTTP/1.1 200 OK\r\nContent-Length: 1\r\nContent-Length: 1\r\n\r\nx".as_slice(),
            b"HTTP/1.1 200 OK\r\nContent-Length: 1\r\nTransfer-Encoding: chunked\r\n\r\n",
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: gzip, chunked\r\n\r\n",
            b"HTTP/1.1 200 OK\r\n Folded: invalid\r\n\r\n",
            b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\npo",
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n4\r\npongXX",
            b"HTTP/1.1 200 OK\r\nContent-Length: 1048577\r\n\r\n",
            b"HTTP/1.1 101 Switching Protocols\r\n\r\n",
        ] {
            assert!(response(&mut Cursor::new(bytes), false).is_err());
        }
        let mut bytes = b"HTTP/1.0 200 OK\r\n\r\n".to_vec();
        bytes.extend(vec![0; MAX_BODY + 1]);
        assert!(response(&mut Cursor::new(bytes), false).is_err());
    }
}
