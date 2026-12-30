//! The small part of HTTP that the transcription format needs. Each connection has one request.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::time::Duration;

const MAX_HEADERS: u64 = 64 * 1024;
const MAX_BODY: usize = 200 * 1024 * 1024;

pub struct Request {
    pub method: String,
    pub path: String,
    pub content_type: String,
    pub body: Vec<u8>,
}

pub struct Part {
    pub name: String,
    pub data: Vec<u8>,
}

pub struct Response {
    pub status: u16,
    pub kind: String,
    pub body: String,
}

impl Response {
    pub fn json(status: u16, body: String) -> Response {
        Response { status, kind: "application/json".into(), body }
    }

    pub fn error(status: u16, message: &str) -> Response {
        Response::json(status, format!("{{\"error\":{{\"message\":{}}}}}", quote(message)))
    }
}

impl Request {
    /// The fields of a multipart/form-data body.
    pub fn form(&self) -> Option<Vec<Part>> {
        if !self.content_type.to_ascii_lowercase().starts_with("multipart/form-data") {
            return None;
        }
        let boundary = parameter(&self.content_type, "boundary")?;
        let mark = format!("--{boundary}").into_bytes();
        let next = [b"\r\n", mark.as_slice()].concat();
        let mut rest = &self.body[find(&self.body, &mark)? + mark.len()..];
        let mut parts = Vec::new();
        while let Some(part) = rest.strip_prefix(b"\r\n") {
            let end = find(part, &next)?;
            let split = find(&part[..end], b"\r\n\r\n")?;
            let headers = String::from_utf8_lossy(&part[..split]);
            let name = headers.lines().find(|l| l.to_ascii_lowercase().starts_with("content-disposition:")).and_then(|l| parameter(l, "name"));
            parts.push(Part { name: name?, data: part[split + 4..end].to_vec() });
            rest = &part[end + next.len()..];
        }
        Some(parts)
    }
}

/// Reads `name=value` or `name="value"` from a header.
fn parameter(header: &str, name: &str) -> Option<String> {
    header.split(';').skip(1).find_map(|p| {
        let (key, value) = p.split_once('=')?;
        key.trim().eq_ignore_ascii_case(name).then(|| value.trim().trim_matches('"').to_string())
    })
}

fn find(bytes: &[u8], what: &[u8]) -> Option<usize> {
    bytes.windows(what.len()).position(|w| w == what)
}

/// None: the client sent nothing.
pub fn read(stream: &mut TcpStream) -> Result<Option<Request>, Response> {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(30)));
    let output = stream.try_clone().map_err(|_| Response::error(500, "The connection failed."))?;
    parse(BufReader::new(stream), output)
}

fn parse(mut input: impl BufRead, mut output: impl Write) -> Result<Option<Request>, Response> {
    let bad = || Response::error(400, "The request is not complete.");
    let mut head = Vec::new();
    let mut limited = (&mut input).take(MAX_HEADERS);
    loop {
        let before = head.len();
        limited.read_until(b'\n', &mut head).map_err(|_| bad())?;
        if head.len() == before {
            return if head.is_empty() { Ok(None) } else { Err(bad()) };
        }
        if &head[before..] == b"\r\n" || &head[before..] == b"\n" {
            break;
        }
    }
    let head = String::from_utf8_lossy(&head).into_owned();
    let mut lines = head.lines();
    let mut first = lines.next().unwrap_or("").split(' ');
    let (method, target) = (first.next().unwrap_or("").to_string(), first.next().ok_or_else(bad)?);
    let path = target.split('?').next().unwrap_or("").to_string();
    let headers: Vec<(String, String)> = lines.filter_map(|l| l.split_once(':')).map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string())).collect();
    let header = |name: &str| headers.iter().find(|h| h.0 == name).map(|h| h.1.as_str());

    if header("expect").is_some_and(|v| v.eq_ignore_ascii_case("100-continue")) {
        let _ = output.write_all(b"HTTP/1.1 100 Continue\r\n\r\n");
    }
    let too_large = || Response::error(413, "The recording is too large.");
    let mut body = Vec::new();
    if header("transfer-encoding").is_some_and(|v| v.to_ascii_lowercase().contains("chunked")) {
        loop {
            let mut line = String::new();
            (&mut input).take(1024).read_line(&mut line).map_err(|_| bad())?;
            let size = usize::from_str_radix(line.trim().split(';').next().unwrap_or(""), 16).map_err(|_| bad())?;
            if size > MAX_BODY - body.len() {
                return Err(too_large());
            }
            if size == 0 {
                break;
            }
            let start = body.len();
            body.resize(start + size, 0);
            input.read_exact(&mut body[start..]).map_err(|_| bad())?;
            input.read_exact(&mut [0; 2]).map_err(|_| bad())?;
        }
    } else if let Some(length) = header("content-length") {
        let length: usize = length.parse().map_err(|_| bad())?;
        if length > MAX_BODY {
            return Err(too_large());
        }
        (&mut input).take(length as u64).read_to_end(&mut body).map_err(|_| bad())?;
        if body.len() < length {
            return Err(bad());
        }
    }
    Ok(Some(Request { method, path, content_type: header("content-type").unwrap_or("").to_string(), body }))
}

pub fn write(stream: &mut TcpStream, response: &Response) {
    let reason = match response.status {
        200 => "OK",
        400 => "Bad Request",
        404 => "Not Found",
        413 => "Payload Too Large",
        502 => "Bad Gateway",
        503 => "Service Unavailable",
        _ => "Internal Server Error",
    };
    let head = format!(
        "HTTP/1.1 {} {reason}\r\nServer: globalstt\r\nAccess-Control-Allow-Origin: *\r\nAccess-Control-Allow-Headers: content-type, authorization\r\nAccess-Control-Allow-Methods: GET, POST, OPTIONS\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        response.status, response.kind, response.body.len()
    );
    // The client can be gone. Then there is nobody to tell.
    let _ = stream.write_all(head.as_bytes()).and_then(|_| stream.write_all(response.body.as_bytes())).and_then(|_| stream.flush());
}

/// A JSON string.
pub fn quote(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const FORM: &str = "--b\r\nContent-Disposition: form-data; name=\"language\"\r\n\r\nms\r\n--b\r\nContent-Disposition: form-data; name=\"file\"; filename=\"a.wav\"\r\nContent-Type: audio/wav\r\n\r\nso\r\n--und\r\n--b--\r\n";

    fn request(head: &str, body: &str) -> Result<Option<Request>, u16> {
        parse(format!("POST /v1/audio/transcriptions?x=1 HTTP/1.1\r\nContent-Type: multipart/form-data; boundary=b\r\n{head}\r\n{body}").as_bytes(), Vec::new()).map_err(|r| r.status)
    }

    fn check(r: Request) {
        assert_eq!((r.method.as_str(), r.path.as_str()), ("POST", "/v1/audio/transcriptions"));
        let form = r.form().unwrap();
        assert_eq!((form[0].name.as_str(), form[0].data.as_slice()), ("language", b"ms".as_slice()));
        assert_eq!((form[1].name.as_str(), form[1].data.as_slice()), ("file", b"so\r\n--und".as_slice()));
    }

    #[test]
    fn reads_a_form_with_a_length_or_in_chunks() {
        check(request(&format!("Content-Length: {}\r\n", FORM.len()), FORM).unwrap().unwrap());
        let (a, b) = FORM.split_at(50);
        check(request("Transfer-Encoding: chunked\r\n", &format!("{:x}\r\n{a}\r\n{:x}\r\n{b}\r\n0\r\n\r\n", a.len(), b.len())).unwrap().unwrap());
    }

    #[test]
    fn rejects_broken_requests() {
        assert_eq!(request("Content-Length: 9999\r\n", FORM).err(), Some(400));
        assert_eq!(request("Content-Length: 99999999999\r\n", "").err(), Some(413));
        assert_eq!(request("Transfer-Encoding: chunked\r\n", "ffffffffffffffff\r\n").err(), Some(413));
        assert!(request("", "").unwrap().unwrap().form().is_none());
        assert!(parse(&b""[..], Vec::new()).ok().unwrap().is_none());
    }

    #[test]
    fn quotes_json() {
        assert_eq!(quote("a \"b\"\\\n한"), "\"a \\\"b\\\"\\\\\\u000a한\"");
    }
}
