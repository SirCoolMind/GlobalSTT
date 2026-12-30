//! Serves TinyASR in the OpenAI transcription format, on 127.0.0.1 only. See README.md.
//!
//! tinyasr-server --models <folder> [--port 8178] [--threads 4]

mod audio;
mod http;
mod speech;

use std::net::{TcpListener, TcpStream};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::time::Instant;

use http::{Request, Response};
use speech::{Speech, Transcript};

const PATH: &str = "/v1/audio/transcriptions";

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let option = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    let number = |name: &str, default: usize| match option(name) {
        Some(v) => v.parse().unwrap_or_else(|_| fail(&format!("{name} needs a number"))),
        None => default,
    };
    let models = option("--models").unwrap_or_else(|| fail("--models <folder> is missing"));
    let port = u16::try_from(number("--port", 8178)).unwrap_or_else(|_| fail("--port is too large"));
    let threads = number("--threads", 4).max(1);

    let started = Instant::now();
    let speech = Speech::load(models.as_ref(), threads).unwrap_or_else(|e| fail(&e));
    eprintln!("models loaded in {:.2} s, {threads} threads", started.elapsed().as_secs_f32());

    // The port opens only when the models are ready, so /health never answers too early.
    let listener = TcpListener::bind(("127.0.0.1", port)).unwrap_or_else(|e| fail(&format!("cannot listen on port {port}: {e}")));
    eprintln!("listening on http://127.0.0.1:{port}{PATH}");
    let speech = Arc::new(speech);
    for stream in listener.incoming().flatten() {
        let speech = speech.clone();
        std::thread::spawn(move || serve(stream, &speech));
    }
}

fn fail(message: &str) -> ! {
    eprintln!("error: {message}");
    std::process::exit(1)
}

fn serve(mut stream: TcpStream, speech: &Speech) {
    let response = match http::read(&mut stream) {
        Ok(Some(request)) => catch_unwind(AssertUnwindSafe(|| answer(&request, speech))).unwrap_or_else(|_| Response::error(500, "The recognition failed.")),
        Ok(None) => return, // the client closed the connection without a request
        Err(response) => response,
    };
    if response.status >= 400 {
        eprintln!("answered {}: {}", response.status, response.body);
    }
    http::write(&mut stream, &response);
}

fn answer(request: &Request, speech: &Speech) -> Response {
    match (request.method.as_str(), request.path.as_str()) {
        ("OPTIONS", _) => Response::json(200, String::new()),
        ("GET", "/health") => Response::json(200, r#"{"status":"ok","engine":"tinyasr"}"#.into()),
        ("POST", PATH) => transcribe(request, speech),
        _ => Response::error(404, "Not found."),
    }
}

fn transcribe(request: &Request, speech: &Speech) -> Response {
    let Some(form) = request.form() else { return Response::error(400, "The request is not multipart/form-data.") };
    let text = |name: &str| form.iter().find(|p| p.name == name).map(|p| String::from_utf8_lossy(&p.data).trim().to_lowercase());
    let Some(file) = form.iter().find(|p| p.name == "file") else { return Response::error(400, "The field file is missing.") };
    let pcm = match audio::read_wav(&file.data) {
        Ok(pcm) => pcm,
        Err(e) => return Response::error(400, e),
    };
    let language = text("language").filter(|l| !l.is_empty() && l != "auto");
    let started = Instant::now();
    let transcript = match speech.transcribe(&pcm, language.as_deref()) {
        Ok(t) => t,
        Err(e) => return Response::error(400, &e),
    };
    // The log has no text, so what the user says is not kept.
    eprintln!("{:.1} s of audio in {:.3} s, language {}", transcript.duration, started.elapsed().as_secs_f32(), transcript.language.code);
    match text("response_format").as_deref() {
        Some("text") => Response { status: 200, kind: "text/plain; charset=utf-8", body: transcript.text() },
        Some("verbose_json") => Response::json(200, verbose(&transcript)),
        _ => Response::json(200, format!("{{\"text\":{}}}", http::quote(&transcript.text()))),
    }
}

/// The same fields as whisper-server, so that apps can use both.
fn verbose(t: &Transcript) -> String {
    let segments: Vec<String> = t.segments.iter().enumerate().map(|(id, s)| {
        let words: Vec<String> = s.words.iter().map(|w| format!("{{\"word\":{},\"start\":{:.2},\"end\":{:.2}}}", http::quote(&w.text), w.start, w.end)).collect();
        format!(
            "{{\"id\":{id},\"text\":{},\"start\":{:.2},\"end\":{:.2},\"avg_logprob\":{:.4},\"words\":[{}]}}",
            http::quote(&s.text), s.start, s.end, s.logp, words.join(",")
        )
    }).collect();
    let probabilities: Vec<String> = t.probabilities.iter().map(|(code, p)| format!("\"{code}\":{p:.4}")).collect();
    format!(
        "{{\"task\":\"transcribe\",\"language\":\"{name}\",\"duration\":{:.2},\"text\":{},\"segments\":[{}],\"detected_language\":\"{name}\",\"language_probabilities\":{{{}}}}}",
        t.duration, http::quote(&t.text()), segments.join(","), probabilities.join(","), name = t.language.name
    )
}
