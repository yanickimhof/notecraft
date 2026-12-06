//! A neural speaker model (WeSpeaker ResNet34 through ONNX Runtime): each stretch of speech becomes a
//! vector of 256 numbers, and two stretches of the same person give vectors pointing the same way.
//! It replaces the built-in voice print when its file is installed.

use crate::SAMPLE_RATE;
use std::f32::consts::PI;
use std::sync::OnceLock;

const FRAME: usize = 400; // 25 ms
const HOP: usize = 160; // 10 ms
const NFFT: usize = 512;
const MELS: usize = 80;
/// Shortest stretch that gives a trustworthy vector (1.2 s).
pub const MIN_SAMPLES: usize = SAMPLE_RATE * 6 / 5;
/// Longest stretch given to the model (30 s): beyond it the middle is enough to know the voice.
const MAX_SAMPLES: usize = SAMPLE_RATE * 30;

fn mel(hz: f32) -> f32 {
    1127.0 * (1.0 + hz / 700.0).ln()
}

/// Triangular filters over the FFT bins, 20 Hz to Nyquist, as Kaldi builds them.
fn filters() -> &'static Vec<Vec<f32>> {
    static F: OnceLock<Vec<Vec<f32>>> = OnceLock::new();
    F.get_or_init(|| {
        let nyq = SAMPLE_RATE as f32 / 2.0;
        let (lo, hi) = (mel(20.0), mel(nyq));
        let delta = (hi - lo) / (MELS + 1) as f32;
        let bins = NFFT / 2;
        (0..MELS)
            .map(|m| {
                let (left, centre, right) =
                    (lo + m as f32 * delta, lo + (m + 1) as f32 * delta, lo + (m + 2) as f32 * delta);
                (0..bins)
                    .map(|k| {
                        let x = mel(k as f32 * nyq / bins as f32);
                        if x > left && x < right {
                            if x <= centre {
                                (x - left) / (centre - left)
                            } else {
                                (right - x) / (right - centre)
                            }
                        } else {
                            0.0
                        }
                    })
                    .collect()
            })
            .collect()
    })
}

fn window() -> &'static Vec<f32> {
    static W: OnceLock<Vec<f32>> = OnceLock::new();
    // Kaldi's "povey" window: a Hann window raised to 0.85
    W.get_or_init(|| {
        (0..FRAME).map(|i| (0.5 - 0.5 * (2.0 * PI * i as f32 / (FRAME - 1) as f32).cos()).powf(0.85)).collect()
    })
}

/// Kaldi-style log mel filterbank (80 bands, 25 ms frames every 10 ms), made to look like what the model
/// was trained on: samples in the 16-bit range, pre-emphasis, mean removed over the stretch.
pub fn fbank(samples: &[f32]) -> Vec<f32> {
    if samples.len() < FRAME {
        return vec![];
    }
    let n = 1 + (samples.len() - FRAME) / HOP;
    let (win, fil) = (window(), filters());
    let mut out = Vec::with_capacity(n * MELS);
    let (mut re, mut im) = (vec![0f32; NFFT], vec![0f32; NFFT]);
    for f in 0..n {
        let mut x: Vec<f32> = samples[f * HOP..f * HOP + FRAME].iter().map(|s| s * 32768.0).collect();
        let mean = x.iter().sum::<f32>() / FRAME as f32;
        x.iter_mut().for_each(|v| *v -= mean);
        for i in (1..FRAME).rev() {
            x[i] -= 0.97 * x[i - 1];
        }
        x[0] -= 0.97 * x[0];
        re.iter_mut().for_each(|v| *v = 0.0);
        im.iter_mut().for_each(|v| *v = 0.0);
        for i in 0..FRAME {
            re[i] = x[i] * win[i];
        }
        crate::diarize::fft(&mut re, &mut im);
        let power: Vec<f32> = (0..NFFT / 2).map(|k| re[k] * re[k] + im[k] * im[k]).collect();
        for band in fil {
            let e: f32 = band.iter().zip(&power).map(|(w, p)| w * p).sum();
            out.push(e.max(f32::EPSILON).ln());
        }
    }
    // mean normalisation over the stretch
    for m in 0..MELS {
        let mean = (0..n).map(|f| out[f * MELS + m]).sum::<f32>() / n as f32;
        (0..n).for_each(|f| out[f * MELS + m] -= mean);
    }
    out
}

/// The loaded model.
pub struct SpeakerNet {
    session: ort::session::Session,
}

impl SpeakerNet {
    pub fn load(path: &std::path::Path) -> Result<SpeakerNet, String> {
        let session =
            ort::session::Session::builder().and_then(|mut b| b.commit_from_file(path)).map_err(|e| e.to_string())?;
        Ok(SpeakerNet { session })
    }

    /// The vector of a stretch of speech (16 kHz mono), of length 1; `None` when it is too short or the
    /// model fails.
    pub fn embed(&mut self, samples: &[f32]) -> Option<Vec<f32>> {
        if samples.len() < MIN_SAMPLES {
            return None;
        }
        let samples = if samples.len() > MAX_SAMPLES {
            let from = (samples.len() - MAX_SAMPLES) / 2;
            &samples[from..from + MAX_SAMPLES]
        } else {
            samples
        };
        let feats = fbank(samples);
        let frames = feats.len() / MELS;
        if frames == 0 {
            return None;
        }
        let input = ort::value::Tensor::from_array(([1usize, frames, MELS], feats)).ok()?;
        let outputs = self.session.run(ort::inputs!["feats" => input]).ok()?;
        let (_, data) = outputs[0].try_extract_tensor::<f32>().ok()?;
        let v = data.to_vec();
        let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
        (norm > 0.0 && v.iter().all(|x| x.is_finite())).then(|| v.into_iter().map(|x| x / norm).collect())
    }
}

pub fn cosine(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Speech made by the macOS voices, 16 kHz mono; `None` when the voice is not installed.
    fn say(voice: &str, text: &str) -> Option<Vec<f32>> {
        let dir = std::env::temp_dir().join(format!("nc-say-{}-{}", std::process::id(), text.len()));
        std::fs::create_dir_all(&dir).ok()?;
        let (a, w) = (dir.join("a.aiff"), dir.join("a.wav"));
        let ok = std::process::Command::new("say").args(["-v", voice, "-o"]).arg(&a).arg(text).status().ok()?.success()
            && std::process::Command::new("afconvert")
                .args(["-f", "WAVE", "-d", "LEI16@16000", "-c", "1"])
                .arg(&a)
                .arg(&w)
                .status()
                .ok()?
                .success();
        let bytes = std::fs::read(&w).ok()?;
        let _ = std::fs::remove_dir_all(&dir);
        ok.then(|| bytes[44..].as_chunks::<2>().0.iter().map(|c| i16::from_le_bytes(*c) as f32 / 32768.0).collect())
    }

    #[test]
    fn the_filterbank_has_80_bands_per_frame() {
        let s: Vec<f32> = (0..16_000).map(|i| (i as f32 * 0.05).sin() * 0.3).collect();
        let f = fbank(&s);
        assert_eq!(f.len(), 98 * MELS);
        assert!(f.iter().all(|x| x.is_finite()));
    }

    /// Real model and real (synthetic) voices: the same voice saying two things is closer than two voices.
    #[test]
    #[ignore = "needs the speaker model and macOS voices"]
    fn the_same_voice_is_closer_than_another_voice() {
        let mut net = SpeakerNet::load(&crate::models::speaker_path()).expect("speaker model installed");
        let voices = ["Thomas", "Daniel", "Samantha"];
        let texts = [
            "Bonjour à tous, nous allons commencer la réunion par un point sur le budget du trimestre et les prochaines étapes du projet.",
            "Merci pour ces explications, je propose que nous validions le calendrier et que chacun envoie ses remarques avant vendredi.",
        ];
        let mut e: Vec<(String, Vec<f32>)> = vec![];
        for v in voices {
            for (i, t) in texts.iter().enumerate() {
                if let Some(s) = say(v, t) {
                    e.push((format!("{v}{i}"), net.embed(&s).expect("embedding")));
                }
            }
        }
        for (na, a) in &e {
            let row: Vec<String> = e.iter().map(|(nb, b)| format!("{nb}:{:.2}", cosine(a, b))).collect();
            eprintln!("{na} -> {}", row.join(" "));
        }
        for (na, a) in &e {
            for (nb, b) in &e {
                let same = na[..na.len() - 1] == nb[..nb.len() - 1];
                if na != nb {
                    let c = cosine(a, b);
                    assert!(if same { c > 0.5 } else { c < 0.5 }, "{na} vs {nb}: {c}");
                }
            }
        }
    }
}
