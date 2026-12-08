//! The audio of a meeting kept on this Mac, one WAV file per track (16 kHz, mono, 16 bit), so a meeting can
//! be checked or transcribed again later. Nothing here leaves the Mac.

use std::fs::File;
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

/// A WAV file written as the meeting goes. The sizes in the header are brought up to date after each write,
/// so the file stays readable even if the app stops before the end.
pub struct WavWriter {
    file: File,
    path: PathBuf,
    samples: u64,
}

const HEADER: u64 = 44;
/// The largest WAV file: its sizes are 32-bit numbers.
const MAX_SAMPLES: u64 = (u32::MAX as u64 - HEADER) / 2;

impl WavWriter {
    pub fn create(path: &Path) -> std::io::Result<WavWriter> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let mut file = File::create(path)?;
        file.write_all(&header(0))?;
        Ok(WavWriter { file, path: path.to_path_buf(), samples: 0 })
    }

    /// Adds samples (-1..1) at the end. Past about 37 hours the rest is not kept.
    pub fn write(&mut self, samples: &[f32]) -> std::io::Result<()> {
        let room = MAX_SAMPLES.saturating_sub(self.samples) as usize;
        let samples = &samples[..samples.len().min(room)];
        if samples.is_empty() {
            return Ok(());
        }
        let mut bytes = Vec::with_capacity(samples.len() * 2);
        for s in samples {
            let v = (s.clamp(-1.0, 1.0) * i16::MAX as f32).round() as i16;
            bytes.extend_from_slice(&v.to_le_bytes());
        }
        self.file.seek(SeekFrom::End(0))?;
        self.file.write_all(&bytes)?;
        self.samples += samples.len() as u64;
        self.file.seek(SeekFrom::Start(0))?;
        self.file.write_all(&header(self.samples))
    }

    pub fn seconds(&self) -> f32 {
        self.samples as f32 / crate::SAMPLE_RATE as f32
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

fn header(samples: u64) -> [u8; 44] {
    let data = (samples * 2) as u32;
    let rate = crate::SAMPLE_RATE as u32;
    let mut h = [0u8; 44];
    h[0..4].copy_from_slice(b"RIFF");
    h[4..8].copy_from_slice(&(36 + data).to_le_bytes());
    h[8..12].copy_from_slice(b"WAVE");
    h[12..16].copy_from_slice(b"fmt ");
    h[16..20].copy_from_slice(&16u32.to_le_bytes());
    h[20..22].copy_from_slice(&1u16.to_le_bytes()); // PCM
    h[22..24].copy_from_slice(&1u16.to_le_bytes()); // mono
    h[24..28].copy_from_slice(&rate.to_le_bytes());
    h[28..32].copy_from_slice(&(rate * 2).to_le_bytes());
    h[32..34].copy_from_slice(&2u16.to_le_bytes());
    h[34..36].copy_from_slice(&16u16.to_le_bytes());
    h[36..40].copy_from_slice(b"data");
    h[40..44].copy_from_slice(&data.to_le_bytes());
    h
}

/// Reads a file written by `WavWriter` back as samples (-1..1). Other WAV layouts are refused.
pub fn read(path: &Path) -> Result<Vec<f32>, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    if bytes.len() < HEADER as usize || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" || bytes[22] != 1 {
        return Err("not a mono WAV file".into());
    }
    let rate = u32::from_le_bytes([bytes[24], bytes[25], bytes[26], bytes[27]]);
    if rate as usize != crate::SAMPLE_RATE || bytes[34] != 16 {
        return Err("not 16 kHz, 16 bit audio".into());
    }
    Ok(bytes[HEADER as usize..]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| i16::from_le_bytes(*b) as f32 / i16::MAX as f32)
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_track_is_written_and_read_back_and_stays_readable_while_it_grows() {
        let dir = std::env::temp_dir().join(format!("nc-wav-{}", std::process::id()));
        let path = dir.join("mic.wav");
        let mut w = WavWriter::create(&path).unwrap();
        w.write(&[0.0, 0.5, -0.5]).unwrap();
        assert_eq!(read(&path).unwrap().len(), 3, "readable before the end");
        w.write(&vec![0.25; crate::SAMPLE_RATE]).unwrap();
        let back = read(&path).unwrap();
        assert_eq!(back.len(), 3 + crate::SAMPLE_RATE);
        assert!((back[1] - 0.5).abs() < 0.001 && (back[2] + 0.5).abs() < 0.001);
        assert!((w.seconds() - 1.0).abs() < 0.01);
        assert_eq!(std::fs::metadata(&path).unwrap().len(), 44 + 2 * back.len() as u64);
        let _ = std::fs::remove_dir_all(dir);
    }
}
