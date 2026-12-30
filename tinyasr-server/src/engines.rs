//! Runs one of the installed engines at a time, and changes to the other one when a request asks for it.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU8, AtomicUsize, Ordering::SeqCst};
use std::sync::{PoisonError, RwLock};
use std::time::Instant;

use crate::http::{Response, quote};
use crate::speech::Speech;
use crate::whisper::{self, Whisper};

struct Info {
    id: &'static str,
    name: &'static str,
    description: &'static str,
    files: &'static [&'static str],
}

const TINYASR: usize = 0;
const ENGINES: [Info; 2] = [
    Info {
        id: "tinyasr",
        name: "TinyASR",
        description: "Malay, English and Korean. Best for Malay mixed with English. Runs on the processor.",
        files: &["models/tinyasr/en-es-it-pt.tzf", "models/tinyasr/id-ms.tzf", "models/tinyasr/ko.tzf", "models/tinyasr/silero_vad.onnx", "models/tinyasr/tinylid.bin"],
    },
    Info {
        id: "whisper-large-v3-turbo",
        name: "Whisper Turbo",
        description: "About 100 languages. Best for English. Uses about 0.9 GB of graphics memory.",
        files: &whisper::FILES,
    },
];

pub enum Engine {
    TinyAsr(Speech),
    Whisper(Whisper),
}

impl Engine {
    fn is(&self, index: usize) -> bool {
        matches!(self, Engine::TinyAsr(_)) == (index == TINYASR)
    }

    fn alive(&self) -> bool {
        match self {
            Engine::TinyAsr(_) => true,
            Engine::Whisper(w) => w.alive(),
        }
    }
}

const STARTING: u8 = 0;
const READY: u8 = 1;
const STOPPED: u8 = 2;

pub struct Engines {
    root: PathBuf,
    threads: usize,
    /// Requests share it. A change needs it alone, so it waits for them, and later requests wait for the change.
    running: RwLock<Option<Engine>>,
    // Copies for /health and /v1/models, which must not wait for a change.
    active: AtomicUsize,
    status: AtomicU8,
}

/// The number of the engine with this id.
pub fn find(id: &str) -> Option<usize> {
    ENGINES.iter().position(|e| e.id == id)
}

fn missing(root: &Path, index: usize) -> Option<PathBuf> {
    ENGINES[index].files.iter().map(|f| root.join(f.replace('/', "\\"))).find(|f| !f.is_file())
}

impl Engines {
    pub fn start(root: PathBuf, threads: usize, first: usize) -> Result<Engines, String> {
        let engines = Engines { root, threads, running: RwLock::new(None), active: AtomicUsize::new(first), status: AtomicU8::new(STARTING) };
        engines.with(Some(first), |_| Response::json(200, String::new()))?;
        Ok(engines)
    }

    /// Answers with the wanted engine, and changes to it first if necessary. None: the engine that runs.
    pub fn with(&self, wanted: Option<usize>, answer: impl FnOnce(&Engine) -> Response) -> Result<Response, String> {
        let fits = |e: &&Engine| wanted.is_none_or(|w| e.is(w)) && e.alive();
        if let Some(engine) = self.running.read().unwrap_or_else(PoisonError::into_inner).as_ref().filter(fits) {
            return Ok(answer(engine));
        }
        let mut running = self.running.write().unwrap_or_else(PoisonError::into_inner);
        // Another request can have made the same change while this one waited.
        if running.as_ref().filter(fits).is_none() {
            self.change(&mut running, wanted.unwrap_or(self.active.load(SeqCst)))?;
        }
        // Answers before it lets others in, so that a request for the other engine cannot come between.
        Ok(answer(running.as_ref().ok_or("No engine is running.")?))
    }

    fn change(&self, running: &mut Option<Engine>, to: usize) -> Result<(), String> {
        let info = &ENGINES[to];
        // Checked first, so that the engine that runs can stay.
        if let Some(file) = missing(&self.root, to) {
            return Err(format!("{} cannot start. Missing file: {}", info.name, file.display()));
        }
        let before = self.active.swap(to, SeqCst);
        self.status.store(STARTING, SeqCst);
        *running = None; // frees the memory before the other engine needs it
        let started = Instant::now();
        match self.load(to) {
            Ok(engine) => {
                *running = Some(engine);
                self.status.store(READY, SeqCst);
                eprintln!("{} is ready after {:.2} s", info.name, started.elapsed().as_secs_f32());
                Ok(())
            }
            Err(e) => {
                let message = format!("{} did not start: {e}", info.name);
                eprintln!("{message}");
                *running = if before == to { None } else { self.load(before).ok() };
                self.active.store(before, SeqCst);
                self.status.store(if running.is_some() { READY } else { STOPPED }, SeqCst);
                Err(message)
            }
        }
    }

    fn load(&self, index: usize) -> Result<Engine, String> {
        if index == TINYASR {
            Speech::load(&self.root.join("models").join("tinyasr"), self.threads).map(Engine::TinyAsr)
        } else {
            Whisper::start(&self.root).map(Engine::Whisper)
        }
    }

    pub fn health(&self) -> Response {
        let (code, status) = match self.status.load(SeqCst) {
            READY => (200, "ok"),
            STARTING => (503, "starting"),
            _ => (503, "stopped"),
        };
        let id = ENGINES[self.active.load(SeqCst)].id;
        let engine = if id == "tinyasr" { id } else { "whisper" };
        Response::json(code, format!("{{\"status\":\"{status}\",\"engine\":\"{engine}\",\"model\":\"{id}\"}}"))
    }

    /// The installed engines, in the format of OpenAI with a few more fields.
    pub fn list(&self) -> Response {
        let active = self.active.load(SeqCst);
        let items: Vec<String> = ENGINES.iter().enumerate().filter(|(i, _)| missing(&self.root, *i).is_none()).map(|(i, e)| {
            format!(
                "{{\"id\":{},\"object\":\"model\",\"created\":0,\"owned_by\":\"globalstt\",\"name\":{},\"description\":{},\"active\":{}}}",
                quote(e.id), quote(e.name), quote(e.description), i == active
            )
        }).collect();
        Response::json(200, format!("{{\"object\":\"list\",\"data\":[{}]}}", items.join(",")))
    }
}
