//! Is anyone speaking in a piece of audio? Looked at before either engine reads it: on a muted or silent
//! track, a speech model writes sentences that nobody said.

use crate::SAMPLE_RATE;

/// Stretches of speech in a piece of audio, as (first sample, end sample).
pub type Regions = Vec<(usize, usize)>;

/// Samples of one look at the voice (40 ms), and the step between two.
const FRAME: usize = SAMPLE_RATE / 25;
const STEP: usize = SAMPLE_RATE / 50;
/// Voiced sound needed in a piece for it to be read (0.3 s): a "yes" passes, a click or a breath does not.
const MIN_VOICED: usize = SAMPLE_RATE * 3 / 10;

/// Without the Silero model: the parts with a pitch, as a voice has and a hiss, a keyboard or a fan do not.
/// Empty when there is less than `MIN_VOICED` of them.
pub fn voiced_regions(samples: &[f32], gate: f32) -> Regions {
    let mut out: Regions = Vec::new();
    let mut at = 0;
    while at + FRAME <= samples.len() {
        let f = &samples[at..at + FRAME];
        if crate::chunker::rms(f) >= gate && crate::diarize::pitch(f).is_some() {
            match out.last_mut() {
                Some(r) if at <= r.1 => r.1 = at + FRAME,
                _ => out.push((at, at + FRAME)),
            }
        }
        at += STEP;
    }
    if out.iter().map(|r| r.1 - r.0).sum::<usize>() < MIN_VOICED {
        out.clear();
    }
    out
}

/// Whether the stretch `from..to` of a piece touches speech, with `pad` samples of leeway.
pub fn heard(regions: &[(usize, usize)], from: usize, to: usize, pad: usize) -> bool {
    regions.iter().any(|&(a, b)| from <= b + pad && to + pad >= a)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A voice-like sound: 150 Hz with harmonics.
    fn voice(secs: f32, amp: f32) -> Vec<f32> {
        let w = 2.0 * std::f32::consts::PI * 150.0 / SAMPLE_RATE as f32;
        (0..(secs * SAMPLE_RATE as f32) as usize)
            .map(|i| amp * ((w * i as f32).sin() + 0.5 * (2.0 * w * i as f32).sin()))
            .collect()
    }

    /// Noise without a pitch.
    fn hiss(secs: f32, amp: f32) -> Vec<f32> {
        let mut x = 12345u32;
        (0..(secs * SAMPLE_RATE as f32) as usize)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                amp * (x as f32 / u32::MAX as f32 * 2.0 - 1.0)
            })
            .collect()
    }

    #[test]
    fn a_muted_or_noisy_track_holds_no_speech() {
        assert!(voiced_regions(&vec![0.0; SAMPLE_RATE * 5], 0.0015).is_empty());
        assert!(voiced_regions(&hiss(5.0, 0.05), 0.0015).is_empty());
        // a very short blip is not enough
        assert!(voiced_regions(&voice(0.1, 0.2), 0.0015).is_empty());
    }

    #[test]
    fn a_voice_is_found_where_it_is() {
        let mut a = hiss(2.0, 0.01);
        a.extend(voice(1.0, 0.2));
        a.extend(hiss(2.0, 0.01));
        let r = voiced_regions(&a, 0.0015);
        let sr = SAMPLE_RATE;
        assert!(heard(&r, 2 * sr, 3 * sr, 0), "{r:?}");
        assert!(!heard(&r, 0, sr, 0), "{r:?}");
    }
}
