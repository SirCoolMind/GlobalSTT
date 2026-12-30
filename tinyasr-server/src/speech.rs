//! Selects the language of a recording and turns it into text.

use std::path::Path;
use std::sync::Mutex;

use tinyasr::{DEFAULT_BEAM, Files, Models, Transcription, Word, lid};

pub struct Language {
    pub code: &'static str,
    pub name: &'static str,
    pack: usize,
}

const PACKS: [&str; 3] = ["en-es-it-pt.tzf", "id-ms.tzf", "ko.tzf"];

/// The languages that a request can name.
const LANGUAGES: [Language; 7] = [
    Language { code: "en", name: "english", pack: 0 },
    Language { code: "ms", name: "malay", pack: 1 },
    Language { code: "ko", name: "korean", pack: 2 },
    Language { code: "id", name: "indonesian", pack: 1 },
    Language { code: "es", name: "spanish", pack: 0 },
    Language { code: "it", name: "italian", pack: 0 },
    Language { code: "pt", name: "portuguese", pack: 0 },
];

/// The languages that the server selects from when a request names none.
const DETECTED: [&str; 3] = ["en", "ms", "ko"];

/// The Malay pack also understands English, but the English pack makes nonsense of Malay. English must therefore be
/// this many times more probable than Malay. In the tests, real English was above 2.1, and mixed speech was at 1.8.
const ENGLISH_OVER_MALAY: f32 = 2.0;

pub struct Segment {
    /// Starts with a space, as the segments of Whisper do, so that apps can join them.
    pub text: String,
    pub start: f32,
    pub end: f32,
    pub logp: f32,
    pub words: Vec<Word>,
}

pub struct Transcript {
    pub language: &'static Language,
    pub probabilities: Vec<(&'static str, f32)>,
    pub duration: f32,
    pub segments: Vec<Segment>,
}

impl Transcript {
    pub fn text(&self) -> String {
        self.segments.iter().map(|s| s.text.as_str()).collect::<String>().trim().to_string()
    }
}

pub struct Speech {
    packs: Vec<Models>,
    detector: lid::Model,
    /// One recording at a time: each one already uses all the threads.
    turn: Mutex<()>,
}

impl Speech {
    pub fn load(folder: &Path, threads: usize) -> Result<Speech, String> {
        let read = |name: &str| std::fs::read(folder.join(name)).map_err(|e| format!("cannot read {}: {e}", folder.join(name).display()));
        let vad = read("silero_vad.onnx")?;
        let mut packs = Vec::new();
        for name in PACKS {
            let mut pack = Models::load(Files { asr: &read(name)?, vad: &vad }).map_err(|e| format!("{name}: {e}"))?;
            pack.set_threads(threads);
            packs.push(pack);
        }
        let mut detector = lid::Model::from_bytes(&read("tinylid.bin")?)?;
        detector.set_vad(&vad)?;
        detector.set_threads(threads);
        Ok(Speech { packs, detector, turn: Mutex::new(()) })
    }

    /// `language`: a code or an English name. Without one, the server detects it.
    pub fn transcribe(&self, pcm: &[f32], language: Option<&str>) -> Result<Transcript, String> {
        let named = match language {
            Some(l) => Some(LANGUAGES.iter().find(|x| x.code == l || x.name == l).ok_or_else(|| {
                format!("The language {l} is not available. Use one of: {}.", LANGUAGES.map(|x| x.code).join(", "))
            })?),
            None => None,
        };
        let _turn = self.turn.lock().unwrap_or_else(|e| e.into_inner());
        let duration = pcm.len() as f32 / tinyasr::SAMPLE_RATE as f32;
        if let Some(language) = named {
            return Ok(Transcript { language, probabilities: Vec::new(), duration, segments: self.recognize(pcm, language)? });
        }
        let probabilities = self.probabilities(pcm);
        if probabilities.is_empty() {
            return Ok(Transcript { language: &LANGUAGES[0], probabilities, duration, segments: Vec::new() });
        }
        // Somebody speaks. If the first language gives no text, the guess was wrong, so the second one gets a try.
        let order = ranked(&probabilities);
        for language in &order[..2] {
            let segments = self.recognize(pcm, language)?;
            if !segments.is_empty() {
                return Ok(Transcript { language, probabilities, duration, segments });
            }
        }
        Ok(Transcript { language: order[0], probabilities, duration, segments: Vec::new() })
    }

    fn recognize(&self, pcm: &[f32], language: &Language) -> Result<Vec<Segment>, String> {
        let mut run = Transcription::new(&self.packs[language.pack], language.code, DEFAULT_BEAM)?;
        run.push(pcm);
        run.finish();
        let mut segments = Vec::new();
        while let Some(words) = run.next() {
            let (Some(first), Some(last)) = (words.first(), words.last()) else { continue };
            let mut text = String::new();
            for (i, w) in words.iter().enumerate() {
                if i == 0 || !w.join {
                    text.push(' ');
                }
                text.push_str(&w.text);
            }
            segments.push(Segment { text, start: first.start, end: last.end, logp: run.logp(), words });
        }
        Ok(segments)
    }

    /// How probable each language of [`DETECTED`] is. Empty when nobody speaks.
    fn probabilities(&self, pcm: &[f32]) -> Vec<(&'static str, f32)> {
        let speech = self.detector.speech(pcm).unwrap_or_default();
        if speech.is_empty() {
            return Vec::new();
        }
        let all = self.detector.restrict(&self.detector.predict_parallel(&speech, lid::Mode::Fast), &DETECTED);
        let names = self.detector.languages();
        DETECTED.iter().map(|&code| (code, names.iter().position(|n| n == code).map_or(0.0, |i| all[i]))).collect()
    }
}

/// The detected languages, the best guess first.
fn ranked(probabilities: &[(&'static str, f32)]) -> Vec<&'static Language> {
    let mut order: Vec<(&str, f32)> = probabilities.iter().map(|&(code, p)| (code, if code == "ms" { p * ENGLISH_OVER_MALAY } else { p })).collect();
    order.sort_by(|a, b| b.1.total_cmp(&a.1));
    order.iter().filter_map(|(code, _)| LANGUAGES.iter().find(|l| l.code == *code)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn first(en: f32, ms: f32, ko: f32) -> &'static str {
        ranked(&[("en", en), ("ms", ms), ("ko", ko)])[0].code
    }

    #[test]
    fn prefers_malay_only_when_english_is_not_clear() {
        assert_eq!(first(0.30, 0.17, 0.01), "ms");
        assert_eq!(first(0.35, 0.16, 0.01), "en");
        assert_eq!(first(0.02, 0.01, 0.9), "ko");
    }

    #[test]
    fn each_language_has_its_pack() {
        for l in &LANGUAGES {
            assert!(PACKS[l.pack].split(['-', '.']).any(|c| c == l.code), "{}", l.code);
        }
    }
}
