//! Reads WAV recordings as 16 kHz mono samples.

const UNREADABLE: &str = "The file is not a WAV recording that this server can read.";

pub fn read_wav(bytes: &[u8]) -> Result<Vec<f32>, &'static str> {
    if bytes.len() < 12 || &bytes[..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err(UNREADABLE);
    }
    let u16_at = |i: usize| bytes.get(i..i + 2).map(|b| u16::from_le_bytes([b[0], b[1]])).ok_or(UNREADABLE);
    let u32_at = |i: usize| bytes.get(i..i + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])).ok_or(UNREADABLE);
    let mut format = None;
    let mut at = 12;
    while at + 8 <= bytes.len() {
        let size = u32_at(at + 4)? as usize;
        let body = at + 8;
        match &bytes[at..at + 4] {
            b"fmt " => {
                let mut kind = u16_at(body)?;
                if kind == 0xFFFE {
                    kind = u16_at(body + 24)?; // "extensible": the real kind is in the sub-format
                }
                format = Some((kind, u16_at(body + 2)? as usize, u32_at(body + 4)?, u16_at(body + 14)?));
            }
            b"data" => {
                let (kind, channels, rate, bits) = format.ok_or(UNREADABLE)?;
                // A program that streams a recording can leave the size open.
                let data = &bytes[body..body.saturating_add(size).min(bytes.len())];
                return samples(data, kind, channels, rate, bits);
            }
            _ => {}
        }
        at = body.saturating_add(size).saturating_add(size & 1);
    }
    Err(UNREADABLE)
}

fn samples(data: &[u8], kind: u16, channels: usize, rate: u32, bits: u16) -> Result<Vec<f32>, &'static str> {
    let one: fn(&[u8]) -> f32 = match (kind, bits) {
        (1, 16) => |b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0,
        (1, 24) => |b| (i32::from_le_bytes([0, b[0], b[1], b[2]]) >> 8) as f32 / 8_388_608.0,
        (1, 32) => |b| i32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f32 / 2_147_483_648.0,
        (3, 32) => |b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]),
        _ => return Err(UNREADABLE),
    };
    if channels == 0 {
        return Err(UNREADABLE);
    }
    let width = bits as usize / 8;
    let mono: Vec<f32> = data.chunks_exact(width * channels).map(|frame| {
        let sample = frame.chunks_exact(width).map(one).sum::<f32>() / channels as f32;
        if sample.is_finite() { sample.clamp(-1.0, 1.0) } else { 0.0 }
    }).collect();
    let pcm = tinyasr::lid::resample(&mono, rate, tinyasr::SAMPLE_RATE);
    if pcm.is_empty() && !mono.is_empty() { Err("The sample rate of the recording is not supported.") } else { Ok(pcm) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wav(kind: u16, channels: u16, rate: u32, bits: u16, data: &[u8]) -> Vec<u8> {
        let mut b = b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0".to_vec();
        b.extend(kind.to_le_bytes());
        b.extend(channels.to_le_bytes());
        b.extend(rate.to_le_bytes());
        b.extend([0; 6]);
        b.extend(bits.to_le_bytes());
        b.extend(b"data");
        b.extend((data.len() as u32).to_le_bytes());
        b.extend(data);
        b
    }

    #[test]
    fn reads_each_format_at_the_same_level() {
        let half = |b: Vec<u8>| read_wav(&b).unwrap().iter().all(|s| (s - 0.5).abs() < 1e-3);
        assert!(half(wav(1, 1, 16000, 16, &16384i16.to_le_bytes())));
        assert!(half(wav(1, 1, 16000, 24, &[0, 0, 0x40])));
        assert!(half(wav(1, 1, 16000, 32, &(1i32 << 30).to_le_bytes())));
        assert!(half(wav(3, 1, 16000, 32, &0.5f32.to_le_bytes())));
        assert!(half(wav(1, 2, 16000, 16, &[0, 0x60, 0, 0x20]))); // 0.75 and 0.25
    }

    #[test]
    fn converts_the_sample_rate() {
        assert_eq!(read_wav(&wav(1, 1, 48000, 16, &vec![0; 96000])).unwrap().len(), 16000);
    }

    #[test]
    fn rejects_what_is_not_a_recording() {
        assert!(read_wav(b"This is a text file, not audio.").is_err());
        assert!(read_wav(b"").is_err());
        let whole = wav(1, 1, 16000, 16, &[0; 8]);
        for n in 0..44 {
            let _ = read_wav(&whole[..n]); // a cut file must not panic
        }
        assert!(read_wav(&wav(1, 0, 16000, 16, &[0; 8])).is_err());
        assert!(read_wav(&wav(6, 1, 16000, 8, &[0; 8])).is_err());
    }
}
