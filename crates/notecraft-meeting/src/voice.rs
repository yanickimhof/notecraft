//! The voice of the person recording, learnt from their meetings so the microphone track can tell them from
//! the others. Kept on this Mac only, as a short list of numbers (no audio), next to the other app data.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// The voice vector of the neural speaker model, and the seconds of speech it was learnt from.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MyVoice {
    pub vector: Vec<f32>,
    pub secs: f32,
}

/// Past this many seconds, new meetings still move the voice a little, so it follows a cold or a new mic.
const MAX_WEIGHT: f32 = 600.0;
/// Speech needed in one meeting before it teaches anything.
pub const MIN_SECS: f32 = 20.0;
/// A meeting whose voice is this far from the known one teaches nothing: it was probably someone else.
const SAME_PERSON: f32 = 0.45;

pub fn path() -> PathBuf {
    crate::models::app_data().join("my-voice.json")
}

pub fn load() -> Option<MyVoice> {
    let v: MyVoice = serde_json::from_str(&std::fs::read_to_string(path()).ok()?).ok()?;
    (!v.vector.is_empty()).then_some(v)
}

pub fn forget() -> std::io::Result<()> {
    match std::fs::remove_file(path()) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// The voice after a meeting where the person recording spoke `secs` seconds with voice `heard`; `None` when
/// the meeting teaches nothing (too little speech, or a voice too far from the known one).
pub fn learn(known: Option<&MyVoice>, heard: &[f32], secs: f32) -> Option<MyVoice> {
    if secs < MIN_SECS || heard.is_empty() {
        return None;
    }
    let Some(k) = known.filter(|k| k.vector.len() == heard.len()) else {
        return Some(MyVoice { vector: heard.to_vec(), secs });
    };
    if cosine(&k.vector, heard) < SAME_PERSON {
        return None;
    }
    let w = k.secs.min(MAX_WEIGHT);
    let mut m: Vec<f32> = k.vector.iter().zip(heard).map(|(a, b)| a * w + b * secs).collect();
    let n = m.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-9);
    m.iter_mut().for_each(|x| *x /= n);
    Some(MyVoice { vector: m, secs: k.secs + secs })
}

pub fn save(v: &MyVoice) -> std::io::Result<()> {
    let p = path();
    if let Some(dir) = p.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(p, serde_json::to_string(v).map_err(std::io::Error::other)?)
}

fn cosine(a: &[f32], b: &[f32]) -> f32 {
    let dot: f32 = a.iter().zip(b).map(|(x, y)| x * y).sum();
    let n = |v: &[f32]| v.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-9);
    dot / (n(a) * n(b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_voice_is_learnt_then_follows_the_same_person_and_ignores_someone_else() {
        assert_eq!(learn(None, &[1.0, 0.0], 5.0), None, "too little speech");
        let first = learn(None, &[1.0, 0.0], 60.0).unwrap();
        assert_eq!(first.secs, 60.0);
        let next = learn(Some(&first), &[0.8, 0.6], 60.0).unwrap();
        assert!(next.vector[1] > 0.0 && next.vector[0] > next.vector[1], "{next:?}");
        assert!((next.vector.iter().map(|x| x * x).sum::<f32>() - 1.0).abs() < 1e-4);
        assert_eq!(learn(Some(&first), &[0.0, 1.0], 60.0), None, "someone else");
    }
}
