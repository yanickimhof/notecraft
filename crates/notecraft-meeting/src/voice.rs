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
    /// Learnt from the sentences read on purpose (Settings, Meetings), not only from calls.
    pub enrolled: bool,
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
        return Some(MyVoice { vector: heard.to_vec(), secs, enrolled: false });
    };
    if cosine(&k.vector, heard) < SAME_PERSON {
        return None;
    }
    let w = k.secs.min(MAX_WEIGHT);
    let mut m: Vec<f32> = k.vector.iter().zip(heard).map(|(a, b)| a * w + b * secs).collect();
    let n = m.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-9);
    m.iter_mut().for_each(|x| *x /= n);
    Some(MyVoice { vector: m, secs: k.secs + secs, enrolled: k.enrolled })
}

/// Seconds of speech needed when the person reads the sentences.
pub const ENROLL_SECS: f32 = 20.0;
/// What a reading counts for against later meetings: calls then refine the voice slowly.
const ENROLL_WEIGHT: f32 = 300.0;
/// Length of the pieces of speech the speaker model looks at.
const ENROLL_PIECE: usize = 3 * crate::SAMPLE_RATE;

/// The sentences to read aloud: varied sounds, about 40 seconds at a calm pace.
pub fn sentences(fr: bool) -> &'static [&'static str] {
    if fr {
        &[
            "Bonjour, je prépare comme d'habitude la réunion de ce matin avec l'équipe.",
            "Le projet avance bien, mais il nous faut encore valider le budget et le planning.",
            "Pouvez-vous m'envoyer le document avant jeudi, avec les chiffres du troisième trimestre ?",
            "Six chats gris se chauffent au soleil près de la fenêtre ouverte.",
            "Nous reprendrons ce point la semaine prochaine, après l'échange avec l'équipe technique.",
            "Merci à tous, je fais un résumé et je vous le partage dans l'après-midi.",
        ]
    } else {
        &[
            "Hello, I am getting ready for this morning's meeting, as usual.",
            "The project is moving well, but we still need to approve the budget and the plan.",
            "Could you send me the document before Thursday, with the figures of the third quarter?",
            "Six grey cats are warming up in the sun next to the open window.",
            "We will come back to this point next week, after talking with the technical team.",
            "Thanks everyone, I will write a summary and share it with you this afternoon.",
        ]
    }
}

/// The parts of a recording (16 kHz mono) where someone speaks: 20 ms frames clearly louder than the
/// quietest ones, with the seconds they make.
pub fn voiced(samples: &[f32]) -> (Vec<f32>, f32) {
    const FRAME: usize = crate::SAMPLE_RATE / 50;
    let rms: Vec<f32> =
        samples.chunks(FRAME).map(|c| (c.iter().map(|x| x * x).sum::<f32>() / c.len().max(1) as f32).sqrt()).collect();
    if rms.is_empty() {
        return (Vec::new(), 0.0);
    }
    let mut sorted = rms.clone();
    sorted.sort_by(f32::total_cmp);
    let floor = sorted[sorted.len() / 5];
    let gate = (floor * 3.0).max(0.004);
    let out: Vec<f32> =
        samples.chunks(FRAME).zip(&rms).filter(|(_, r)| **r > gate).flat_map(|(c, _)| c.iter().copied()).collect();
    let secs = out.len() as f32 / crate::SAMPLE_RATE as f32;
    (out, secs)
}

/// The voice heard while the person read the sentences, from 3-second pieces of their speech; `Err` says
/// what is missing (the speaker model, or enough speech).
#[cfg(target_os = "macos")]
pub fn enroll(samples: &[f32]) -> Result<MyVoice, String> {
    let (speech, secs) = voiced(samples);
    if secs < ENROLL_SECS {
        return Err(format!("too little speech ({secs:.0} s)"));
    }
    let path = crate::models::speaker_path();
    if !crate::models::speaker_installed() {
        return Err("speaker model missing".into());
    }
    let mut net = crate::speaker_net::SpeakerNet::load(&path)?;
    let vectors: Vec<Vec<f32>> = speech.chunks(ENROLL_PIECE).filter_map(|p| net.embed(p)).collect();
    average(&vectors)
        .map(|vector| MyVoice { vector, secs: ENROLL_WEIGHT, enrolled: true })
        .ok_or_else(|| "the speaker model heard nothing".to_string())
}

#[cfg(not(target_os = "macos"))]
pub fn enroll(_samples: &[f32]) -> Result<MyVoice, String> {
    Err("only available on macOS".to_string())
}

/// Mean of unit vectors, made unit again; `None` for no vectors.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn average(vectors: &[Vec<f32>]) -> Option<Vec<f32>> {
    let first = vectors.first()?;
    let mut m = vec![0.0f32; first.len()];
    let dim = first.len();
    for v in vectors.iter().filter(|v| v.len() == dim) {
        m.iter_mut().zip(v).for_each(|(a, b)| *a += b);
    }
    let n = m.iter().map(|x| x * x).sum::<f32>().sqrt();
    (n > 0.0).then(|| m.into_iter().map(|x| x / n).collect())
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

    #[test]
    fn only_the_spoken_parts_of_a_reading_count() {
        let sr = crate::SAMPLE_RATE;
        let hiss: Vec<f32> = (0..sr * 2).map(|i| ((i * 7919 % 101) as f32 / 101.0 - 0.5) * 0.002).collect();
        let tone: Vec<f32> = (0..sr * 3).map(|i| (i as f32 * 0.07).sin() * 0.2).collect();
        let audio: Vec<f32> = [hiss.clone(), tone, hiss].concat();
        let (speech, secs) = voiced(&audio);
        assert!((secs - 3.0).abs() < 0.1, "{secs}");
        assert_eq!(speech.len(), sr * 3);
        assert_eq!(voiced(&[]).1, 0.0);
    }

    #[test]
    fn the_reading_voice_is_the_mean_of_its_pieces() {
        let m = average(&[vec![1.0, 0.0], vec![0.0, 1.0]]).unwrap();
        assert!((m[0] - m[1]).abs() < 1e-6 && (m[0] * m[0] + m[1] * m[1] - 1.0).abs() < 1e-5);
        assert_eq!(average(&[]), None);
        assert!(sentences(true).len() >= 5 && sentences(false).len() == sentences(true).len());
    }
}
