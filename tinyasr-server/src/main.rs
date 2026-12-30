//! The local speech-to-text server, in the OpenAI format, on 127.0.0.1 only. See README.md.
//! It runs TinyASR itself, and Whisper as a helper program.
//!
//! globalstt-server --root <project folder> [--model tinyasr] [--port 8178] [--threads 4]

mod audio;
mod engines;
mod http;
mod speech;
mod whisper;

use std::net::{TcpListener, TcpStream};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::time::Instant;

use engines::{Engine, Engines};
use http::{Part, Request, Response};
use speech::{Speech, Transcript};

const PATH: &str = "/v1/audio/transcriptions";

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let option = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    let number = |name: &str, default: usize| match option(name) {
        Some(v) => v.parse().unwrap_or_else(|_| fail(&format!("{name} needs a number"))),
        None => default,
    };
    let root = option("--root").unwrap_or_else(|| fail("--root <project folder> is missing"));
    let model = option("--model").unwrap_or_else(|| "tinyasr".into());
    let first = engines::find(&model).unwrap_or_else(|| fail(&format!("there is no model {model}")));
    let port = u16::try_from(number("--port", 8178)).unwrap_or_else(|_| fail("--port is too large"));
    let threads = number("--threads", 4).max(1);

    whisper::end_helpers_with_this_program();
    let engines = Arc::new(Engines::start(root.into(), threads, first).unwrap_or_else(|e| fail(&e)));

    // The port opens only when an engine is ready, so nobody has to wait for the first start.
    let listener = TcpListener::bind(("127.0.0.1", port)).unwrap_or_else(|e| fail(&format!("cannot listen on port {port}: {e}")));
    eprintln!("listening on http://127.0.0.1:{port}{PATH}");
    for stream in listener.incoming().flatten() {
        let engines = engines.clone();
        std::thread::spawn(move || serve(stream, &engines));
    }
}

fn fail(message: &str) -> ! {
    eprintln!("error: {message}");
    std::process::exit(1)
}

fn serve(mut stream: TcpStream, engines: &Engines) {
    let (response, health) = match http::read(&mut stream) {
        Ok(Some(request)) => (
            catch_unwind(AssertUnwindSafe(|| answer(&request, engines))).unwrap_or_else(|_| Response::error(500, "The recognition failed.")),
            request.path == "/health",
        ),
        Ok(None) => return, // the client closed the connection without a request
        Err(response) => (response, false),
    };
    if response.status >= 400 && !health {
        eprintln!("answered {}: {}", response.status, response.body);
    }
    http::write(&mut stream, &response);
}

fn answer(request: &Request, engines: &Engines) -> Response {
    match (request.method.as_str(), request.path.as_str()) {
        ("OPTIONS", _) => Response::json(200, String::new()),
        ("GET", "/health") => engines.health(),
        ("GET", "/v1/models") => engines.list(),
        ("POST", PATH) => transcribe(request, engines),
        // Used by the menu of the tray icon.
        ("POST", path) => match path.strip_prefix("/v1/models/").and_then(|p| p.strip_suffix("/load")).and_then(engines::find) {
            Some(model) => engines.with(Some(model), |_| engines.health()).unwrap_or_else(|e| Response::error(500, &e)),
            None => Response::error(404, "Not found."),
        },
        _ => Response::error(404, "Not found."),
    }
}

fn field(form: &[Part], name: &str) -> Option<String> {
    form.iter().find(|p| p.name == name).map(|p| String::from_utf8_lossy(&p.data).trim().to_lowercase())
}

fn transcribe(request: &Request, engines: &Engines) -> Response {
    let Some(form) = request.form() else { return Response::error(400, "The request is not multipart/form-data.") };
    let Some(file) = form.iter().find(|p| p.name == "file") else { return Response::error(400, "The field file is missing.") };
    // Apps can send any name. One that is not ours means the engine that runs.
    let wanted = field(&form, "model").and_then(|m| engines::find(&m));
    let attempt = |died: &mut bool| {
        engines.with(wanted, |engine| match engine {
            Engine::TinyAsr(speech) => recognize(&form, file, speech),
            Engine::Whisper(whisper) => {
                let response = whisper.transcribe(&request.content_type, &request.body);
                *died = response.status == 502 && !whisper.alive_after_a_moment();
                response
            }
        }).unwrap_or_else(|e| Response::error(500, &e))
    };
    let mut died = false;
    let response = attempt(&mut died);
    // If Whisper has died, the second attempt starts it again, so the recording is not lost.
    if died { attempt(&mut false) } else { response }
}

fn recognize(form: &[Part], file: &Part, speech: &Speech) -> Response {
    let pcm = match audio::read_wav(&file.data) {
        Ok(pcm) => pcm,
        Err(e) => return Response::error(400, e),
    };
    let language = field(form, "language").filter(|l| !l.is_empty() && l != "auto");
    let started = Instant::now();
    let transcript = match speech.transcribe(&pcm, language.as_deref()) {
        Ok(t) => t,
        Err(e) => return Response::error(400, &e),
    };
    // The log has no text, so what the user says is not kept.
    eprintln!("{:.1} s of audio in {:.3} s, language {}", transcript.duration, started.elapsed().as_secs_f32(), transcript.language.code);
    match field(form, "response_format").as_deref() {
        Some("text") => Response { status: 200, kind: "text/plain; charset=utf-8".into(), body: transcript.text() },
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
