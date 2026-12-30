//! Runs whisper-server.exe as a helper on a free port of 127.0.0.1, and passes requests on to it.

use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use crate::http::Response;

const EXE: &str = "bin/whisper-server.exe";
const MODEL: &str = "models/ggml-large-v3-turbo-q5_0.bin";
const VAD: &str = "models/ggml-silero-v6.2.0.bin";
const WARM_UP: &str = "warmup.wav";
pub const FILES: [&str; 4] = [EXE, MODEL, VAD, WARM_UP];

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub struct Whisper {
    child: Mutex<Child>,
    port: u16,
}

impl Whisper {
    pub fn start(root: &Path) -> Result<Whisper, String> {
        let file = |name: &str| root.join(name.replace('/', "\\"));
        let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).and_then(|l| l.local_addr()).map_err(|e| format!("no free port: {e}"))?.port();
        let child = Command::new(file(EXE))
            .current_dir(root.join("bin"))
            .arg("-m").arg(file(MODEL))
            // --vad finds the speech first, so silence gives no text.
            .arg("--vad").arg("--vad-model").arg(file(VAD))
            // whisper-server wraps lines after 60 characters, also in the middle of a word. These two prevent it.
            .args(["--max-len", "2000", "--split-on-word"])
            .args(["-l", "auto", "--host", "127.0.0.1", "--port", &port.to_string(), "--inference-path", crate::PATH])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|e| format!("cannot run {}: {e}", file(EXE).display()))?;
        let whisper = Whisper { child: Mutex::new(child), port };

        let started = Instant::now();
        while !whisper.send("GET", "/health", "", &[], 2).is_ok_and(|r| r.status == 200) {
            if !whisper.alive() {
                return Err("whisper-server.exe stopped. The log shows why.".into());
            }
            if started.elapsed() > Duration::from_secs(60) {
                return Err("it was not ready after 60 seconds.".into());
            }
            std::thread::sleep(Duration::from_millis(50));
        }

        // whisper.cpp v1.9.2 crashes when the first recording has no speech and the request asks for verbose_json.
        // One recording with speech prevents it.
        let wav = std::fs::read(file(WARM_UP)).map_err(|e| format!("cannot read {WARM_UP}: {e}"))?;
        let body = [b"--warm\r\nContent-Disposition: form-data; name=\"file\"; filename=\"a.wav\"\r\n\r\n", wav.as_slice(), b"\r\n--warm--\r\n"].concat();
        let answer = whisper.send("POST", crate::PATH, "multipart/form-data; boundary=warm", &body, 60)?;
        if answer.status != 200 { Err(format!("the first recording failed: {}", answer.body)) } else { Ok(whisper) }
    }

    pub fn alive(&self) -> bool {
        matches!(self.child.lock().unwrap_or_else(PoisonError::into_inner).try_wait(), Ok(None))
    }

    /// A program that ends closes its connections a moment before Windows reports its end.
    pub fn alive_after_a_moment(&self) -> bool {
        std::thread::sleep(Duration::from_millis(300));
        self.alive()
    }

    pub fn transcribe(&self, content_type: &str, body: &[u8]) -> Response {
        self.send("POST", crate::PATH, content_type, body, 300).unwrap_or_else(|e| Response::error(502, &format!("Whisper gave no answer: {e}")))
    }

    fn send(&self, method: &str, path: &str, content_type: &str, body: &[u8], seconds: u64) -> Result<Response, String> {
        let exchange = || -> std::io::Result<Vec<u8>> {
            let mut stream = TcpStream::connect_timeout(&SocketAddr::from((Ipv4Addr::LOCALHOST, self.port)), Duration::from_secs(2))?;
            stream.set_read_timeout(Some(Duration::from_secs(seconds)))?;
            stream.set_write_timeout(Some(Duration::from_secs(30)))?;
            let head = format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
            stream.write_all(head.as_bytes())?;
            stream.write_all(body)?;
            let mut answer = Vec::new();
            stream.read_to_end(&mut answer)?;
            Ok(answer)
        };
        parse(&exchange().map_err(|e| e.to_string())?).ok_or_else(|| "the answer is not complete".into())
    }
}

impl Drop for Whisper {
    fn drop(&mut self) {
        let child = self.child.get_mut().unwrap_or_else(PoisonError::into_inner);
        let _ = child.kill();
        let _ = child.wait();
    }
}

fn parse(answer: &[u8]) -> Option<Response> {
    let split = answer.windows(4).position(|w| w == b"\r\n\r\n")?;
    let head = String::from_utf8_lossy(&answer[..split]);
    let status = head.split(' ').nth(1)?.parse().ok()?;
    let header = |name: &str| head.lines().skip(1).filter_map(|l| l.split_once(':')).find(|(k, _)| k.trim().eq_ignore_ascii_case(name)).map(|(_, v)| v.trim().to_string());
    let body = answer[split + 4..].get(..header("content-length")?.parse().ok()?)?;
    Some(Response { status, kind: header("content-type").unwrap_or_else(|| "application/json".into()), body: String::from_utf8_lossy(body).into_owned() })
}

/// Makes Windows end the helper when this program ends for any reason, also when it is killed.
pub fn end_helpers_with_this_program() {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateJobObjectW(security: *const u8, name: *const u16) -> isize;
        fn SetInformationJobObject(job: isize, class: i32, info: *const u64, size: u32) -> i32;
        fn AssignProcessToJobObject(job: isize, process: isize) -> i32;
        fn GetCurrentProcess() -> isize;
    }
    const EXTENDED_LIMIT_INFORMATION: i32 = 9;
    const KILL_ON_JOB_CLOSE: u64 = 0x2000;
    // JOBOBJECT_EXTENDED_LIMIT_INFORMATION has 144 bytes on x64. LimitFlags is at byte 16.
    let mut info = [0u64; 18];
    info[2] = KILL_ON_JOB_CLOSE;
    // The job stays open until this program ends, and helpers join it by themselves.
    let done = unsafe {
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        job != 0 && SetInformationJobObject(job, EXTENDED_LIMIT_INFORMATION, info.as_ptr(), size_of_val(&info) as u32) != 0 && AssignProcessToJobObject(job, GetCurrentProcess()) != 0
    };
    if !done {
        eprintln!("warning: Whisper may stay open if this program is killed");
    }
}

#[cfg(test)]
mod tests {
    use super::parse;

    #[test]
    fn reads_only_complete_answers() {
        let r = parse(b"HTTP/1.1 400 Bad Request\r\ncontent-type: text/x\r\nContent-Length: 2\r\n\r\nhi").unwrap();
        assert_eq!((r.status, r.kind.as_str(), r.body.as_str()), (400, "text/x", "hi"));
        assert!(parse(b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\n\r\nhi").is_none());
        assert!(parse(b"").is_none());
    }
}
