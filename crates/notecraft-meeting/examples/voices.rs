//! Manual check: how far apart do the macOS voices sound to the speaker model?
//! Usage: voices "Voice one" "Voice two" ...   (all the French voices when none is given)
#![allow(clippy::unwrap_used)]
#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("voices uses the macOS voices and the macOS speaker model only");
}

#[cfg(target_os = "macos")]
use notecraft_meeting::speaker_net::{cosine, SpeakerNet};
#[cfg(target_os = "macos")]
use std::process::Command;

#[cfg(target_os = "macos")]
const TEXT: &str = "Bonjour à tous, merci d'être venus. Nous allons commencer par le point sur le budget du trimestre, puis nous parlerons du calendrier. Je pense que le projet avance bien, mais il faudra encore valider les tests avant la fin du mois.";

#[cfg(target_os = "macos")]
fn main() {
    let mut voices: Vec<String> = std::env::args().skip(1).collect();
    if voices.is_empty() {
        let out = Command::new("say").args(["-v", "?"]).output().expect("say");
        for l in String::from_utf8_lossy(&out.stdout).lines() {
            if l.contains(" fr_") {
                if let Some(name) = l.split("  ").next() {
                    voices.push(name.trim().to_string());
                }
            }
        }
    }
    let mut net = SpeakerNet::load(&notecraft_meeting::models::speaker_path()).expect("speaker model");
    let dir = std::env::temp_dir().join(format!("nc-voices-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut prints: Vec<(String, Vec<f32>)> = Vec::new();
    for (i, v) in voices.iter().enumerate() {
        let (aiff, wav) = (dir.join(format!("{i}.aiff")), dir.join(format!("{i}.wav")));
        let ok = Command::new("say").args(["-v", v, "-o"]).arg(&aiff).arg(TEXT).status().is_ok_and(|s| s.success())
            && Command::new("afconvert")
                .args(["-f", "WAVE", "-d", "LEF32@16000", "-c", "1"])
                .arg(&aiff)
                .arg(&wav)
                .status()
                .is_ok_and(|s| s.success());
        if !ok {
            eprintln!("voice {v}: not available");
            continue;
        }
        let b = std::fs::read(&wav).unwrap();
        let at = b.windows(4).position(|w| w == b"data").unwrap() + 8;
        let all: Vec<f32> = b[at..].as_chunks::<4>().0.iter().map(|c| f32::from_le_bytes(*c)).collect();
        // the average print of the pieces of 4 seconds
        let mut sum: Vec<f32> = Vec::new();
        let mut n = 0f32;
        for c in all.chunks(4 * 16_000).filter(|c| c.len() >= 3 * 16_000) {
            if let Some(e) = net.embed(c) {
                if sum.is_empty() {
                    sum = vec![0.0; e.len()];
                }
                sum.iter_mut().zip(&e).for_each(|(s, x)| *s += x);
                n += 1.0;
            }
        }
        if n > 0.0 {
            sum.iter_mut().for_each(|s| *s /= n);
            prints.push((v.clone(), sum));
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    println!("{} voices; cosine between pairs (the app says: same person from 0.50)", prints.len());
    for i in 0..prints.len() {
        for j in i + 1..prints.len() {
            println!("{:.2}  {}  /  {}", cosine(&prints[i].1, &prints[j].1), prints[i].0, prints[j].0);
        }
    }
}
