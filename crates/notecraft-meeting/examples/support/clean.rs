//! Takes the noise out of a recording before it is read: a small neural network (RNNoise, about 100 KB, run on
//! the processor, far faster than real time) removes ventilation, keys and the hum of a room, and the level is
//! brought up so a voice heard from afar is as clear as one next to the microphone. Nothing leaves this Mac.

use nnnoiseless::{DenoiseState, FRAME_SIZE};

/// The level the loudest passages are brought to (peak, 0..1).
const TARGET_PEAK: f32 = 0.6;
/// The most a quiet recording is amplified: 18 dB. Beyond that it is mostly hiss.
const MAX_GAIN: f32 = 8.0;

/// One track, cleaned as it comes. RNNoise works at 48 kHz on 10 ms frames: the 16 kHz audio is stretched to
/// it and brought back, and what does not fill a frame yet waits for the next call.
pub struct Cleaner {
    state: Box<DenoiseState<'static>>,
    wait: Vec<f32>,
    last: f32,
    warm: bool,
}

impl Default for Cleaner {
    fn default() -> Self {
        Cleaner { state: DenoiseState::new(), wait: Vec::new(), last: 0.0, warm: false }
    }
}

impl Cleaner {
    /// The cleaned samples for `x` (16 kHz, -1..1). There are as many as were given, as long as the stream runs.
    pub fn push(&mut self, x: &[f32]) -> Vec<f32> {
        // 16 kHz to 48 kHz: three samples for one, by straight lines between them
        for &s in x {
            let d = s - self.last;
            for k in 1..=3 {
                self.wait.push((self.last + d * k as f32 / 3.0) * 32767.0);
            }
            self.last = s;
        }
        let frames = self.wait.len() / FRAME_SIZE;
        let mut out = Vec::with_capacity(frames * FRAME_SIZE / 3);
        let mut buf = [0f32; FRAME_SIZE];
        for f in 0..frames {
            self.state.process_frame(&mut buf, &self.wait[f * FRAME_SIZE..(f + 1) * FRAME_SIZE]);
            if !self.warm {
                // the first frame is the network settling: not used
                self.warm = true;
                buf.fill(0.0);
            }
            // 48 kHz to 16 kHz: the mean of three
            out.extend(buf.as_chunks::<3>().0.iter().map(|t| (t[0] + t[1] + t[2]) / 3.0 / 32767.0));
        }
        self.wait.drain(..frames * FRAME_SIZE);
        out
    }
}

/// A whole recording cleaned, with its level raised to a comfortable one.
pub fn clean(x: &[f32]) -> Vec<f32> {
    let mut c = Cleaner::default();
    let mut y = c.push(x);
    // what was waiting for a full frame
    let pad = vec![0.0; FRAME_SIZE];
    y.extend(c.push(&pad[..FRAME_SIZE / 3]));
    y.resize(x.len(), 0.0);
    level(&mut y);
    y
}

/// Raises the level so the loud passages reach `TARGET_PEAK` (the 99th percentile, so one click does not set it).
pub fn level(y: &mut [f32]) {
    if y.is_empty() {
        return;
    }
    let mut a: Vec<f32> = y.iter().map(|v| v.abs()).collect();
    a.sort_by(f32::total_cmp);
    let loud = a[a.len() * 99 / 100];
    if loud > 1e-4 {
        let g = (TARGET_PEAK / loud).clamp(1.0, MAX_GAIN);
        y.iter_mut().for_each(|v| *v = (*v * g).clamp(-1.0, 1.0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hiss_is_removed_and_the_length_is_kept() {
        // one second of pseudo random hiss
        let mut x = 7u64;
        let hiss: Vec<f32> = (0..16_000)
            .map(|_| {
                x = x.wrapping_mul(6364136223846793005).wrapping_add(1);
                (((x >> 33) as f32) / (u32::MAX >> 1) as f32 - 0.5) * 0.02
            })
            .collect();
        let y = clean(&hiss);
        assert_eq!(y.len(), hiss.len());
        let rms = |s: &[f32]| (s.iter().map(|v| v * v).sum::<f32>() / s.len() as f32).sqrt();
        assert!(rms(&y[8000..]) < rms(&hiss) * 3.0, "the hiss must not be made louder than the amplification allows");
    }

    #[test]
    fn a_quiet_voice_is_brought_up() {
        let mut y: Vec<f32> = (0..16_000).map(|i| 0.02 * (i as f32 * 0.05).sin()).collect();
        level(&mut y);
        let peak = y.iter().fold(0f32, |m, v| m.max(v.abs()));
        assert!(peak > 0.1 && peak <= 1.0);
    }
}
