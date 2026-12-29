//! The PCM source selected by the driver. The call thread holds samples and a position, with no file access.

use std::fs::File;
use std::io::Read;
use std::path::Path;

const LIMIT: u64 = 32 << 20;
const OUTPUT_RATE: u64 = 48_000;
const BAD: &str = "invalid or truncated RIFF/WAVE file";
const FORMAT: &str = "WAV must be mono or stereo 16-bit PCM at 8000–192000 Hz";

#[derive(Debug, PartialEq)]
pub struct Wav {
    samples: Vec<i16>,
    rate: u64,
}

impl Wav {
    pub fn read(path: &Path) -> Result<Self, String> {
        let load = || {
            let meta = std::fs::metadata(path).map_err(|e| e.to_string())?;
            if !meta.is_file() || meta.len() > LIMIT {
                return Err("WAV must be a regular file of at most 32 MiB".into());
            }
            let mut bytes = Vec::with_capacity(meta.len() as usize);
            File::open(path).and_then(|f| f.take(LIMIT + 1).read_to_end(&mut bytes)).map_err(|e| e.to_string())?;
            if bytes.len() as u64 > LIMIT {
                return Err("WAV exceeds 32 MiB".into());
            }
            Self::parse(&bytes).map_err(str::to_owned)
        };
        load().map_err(|e| format!("microphone WAV {}: {e}", path.display()))
    }

    pub fn parse(bytes: &[u8]) -> Result<Self, &'static str> {
        if bytes.get(..4) != Some(b"RIFF") || bytes.get(8..12) != Some(b"WAVE") {
            return Err(BAD);
        }
        let size = u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as usize;
        let mut chunks = bytes.get(12..size.checked_add(8).ok_or(BAD)?).ok_or(BAD)?;
        let (mut fmt, mut data) = (None, None);
        while let Some(head) = chunks.get(..8) {
            let len = u32::from_le_bytes(head[4..8].try_into().unwrap()) as usize;
            let end = 8usize.checked_add(len).ok_or(BAD)?;
            let chunk = chunks.get(8..end).ok_or(BAD)?;
            match &head[..4] {
                b"fmt " => fmt = Some(chunk),
                b"data" => data = Some(chunk),
                _ => {}
            }
            chunks = chunks.get(end.checked_add(len % 2).ok_or(BAD)?..).ok_or(BAD)?;
        }
        if !chunks.is_empty() { return Err(BAD); }
        let fmt = fmt.filter(|c| c.len() >= 16).ok_or(BAD)?;
        let u16_at = |n| u16::from_le_bytes([fmt[n], fmt[n + 1]]);
        let channels = usize::from(u16_at(2));
        let rate = u64::from(u32::from_le_bytes(fmt[4..8].try_into().unwrap()));
        if u16_at(0) != 1 || !matches!(channels, 1 | 2) || !(8000..=192000).contains(&rate)
            || u16_at(14) != 16 || usize::from(u16_at(12)) != channels * 2
        {
            return Err(FORMAT);
        }
        let data = data.filter(|d| !d.is_empty() && d.len() % (channels * 2) == 0).ok_or(BAD)?;
        let samples = data.chunks_exact(channels * 2).map(|pcm| {
            let left = i16::from_le_bytes([pcm[0], pcm[1]]);
            if channels == 1 { left } else {
                let right = i16::from_le_bytes([pcm[2], pcm[3]]);
                ((i32::from(left) + i32::from(right)) / 2) as i16
            }
        }).collect();
        Ok(Self { samples, rate })
    }

    /// Fill a 48 kHz mono buffer. The position keeps its fractional sample across frames and wraps at EOF.
    pub fn fill(&self, position: &mut u64, out: &mut [i16]) {
        let span = self.samples.len() as u64 * OUTPUT_RATE;
        *position %= span;
        for sample in out {
            let at = (*position / OUTPUT_RATE) as usize;
            let fraction = (*position % OUTPUT_RATE) as i32;
            let a = i32::from(self.samples[at]);
            let b = i32::from(self.samples[(at + 1) % self.samples.len()]);
            *sample = ((a * (OUTPUT_RATE as i32 - fraction) + b * fraction) / OUTPUT_RATE as i32) as i16;
            *position = (*position + self.rate) % span;
        }
    }
}
