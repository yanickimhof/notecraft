//! Transcribes the audio kept for a meeting again, with other settings, to compare with what was written
//! live. Runs on this Mac only, on a background thread; nothing is sent anywhere.

use crate::trace::SessionTrace;
use crate::transcribe::{Event, Transcriber};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// The settings of a new transcription.
#[derive(Debug, Clone, Default)]
pub struct Options {
    /// The Whisper model file (Parakeet uses its own files).
    pub model: PathBuf,
    pub model_id: String,
    /// "auto", "fr", "en"...
    pub language: String,
    pub vocabulary: String,
    /// "auto", "whisper" or "parakeet".
    pub engine: String,
    /// Names of the speakers: the person recording, and the others.
    pub me: String,
    pub others: String,
    /// Skip the parts without speech with the Silero model (when downloaded).
    pub vad: bool,
    /// How many people are expected at most (0 = unknown).
    pub speakers: usize,
}

/// Shared with the app while it runs: seconds of audio done and to do, and a way to stop.
#[derive(Debug, Default)]
pub struct Progress {
    pub done: AtomicU64,
    pub total: AtomicU64,
    pub cancel: AtomicBool,
}

/// The new transcript, one line per piece as in the page, and what happened.
#[derive(Debug, Clone, Default)]
pub struct Outcome {
    pub lines: Vec<String>,
    pub trace: SessionTrace,
}

/// How a track is handed to the transcriber.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Role {
    /// The microphone next to the other people's track: the person recording, or voices of the room.
    Me,
    /// Voices told apart ("Speaker 1"...).
    Voices,
    /// One unnamed voice.
    Plain,
}

/// Pieces handed to the transcriber ahead of what it has done, so that Stop is quick.
const AHEAD: usize = 3;

/// How the tracks of a recording are labelled: `mic` and `system` are what was kept; `room` says the
/// microphone alone was recorded with the voices told apart.
fn roles(mic: Option<&[f32]>, system: Option<&[f32]>, room: bool) -> (Option<Role>, Option<Role>) {
    match (mic, system) {
        (Some(_), Some(_)) => (Some(Role::Me), Some(Role::Voices)),
        (Some(_), None) => (Some(if room { Role::Voices } else { Role::Plain }), None),
        (None, Some(_)) => (None, Some(Role::Voices)),
        (None, None) => (None, None),
    }
}

/// Cuts a track the way it is cut live: at pauses, 6 to 25 s. Returns (start sample, piece).
fn cut(audio: &[f32]) -> Vec<(usize, Vec<f32>)> {
    let mut out = Vec::new();
    let mut pos = 0;
    while let Some(n) = crate::chunker::next_cut(&audio[pos..]) {
        out.push((pos, audio[pos..pos + n].to_vec()));
        pos += n;
    }
    if pos < audio.len() {
        out.push((pos, audio[pos..].to_vec()));
    }
    out
}

/// A track in which nothing was ever said: every tenth of a second is below the noise floor.
pub fn is_silent(audio: &[f32]) -> bool {
    let window = crate::SAMPLE_RATE / 10;
    audio.chunks(window.max(1)).all(|w| (w.iter().map(|x| x * x).sum::<f32>() / w.len() as f32).sqrt() < 0.001)
}

/// Transcribes a recording again from the audio files listed in its trace, kept in `dir`. `room` is true
/// when the microphone alone was recorded with the voices told apart. A track with no sound is skipped.
pub fn run(dir: &Path, audio: &[String], room: bool, opts: &Options, progress: &Progress) -> Result<Outcome, String> {
    let load = |suffix: &str| {
        let Some(name) = audio.iter().find(|a| a.ends_with(suffix)) else { return Ok(None) };
        let p = dir.join(name);
        if !p.exists() {
            return Ok(None);
        }
        // a silent track would only give the engine something to invent
        crate::wav::read(&p).map(|a| (!is_silent(&a)).then_some(a))
    };
    let (mic, system) = (load("-mic.wav")?, load("-system.wav")?);
    if mic.is_none() && system.is_none() {
        return Err("no audio kept for this recording (or only silence)".into());
    }
    let (mic_role, sys_role) = roles(mic.as_deref(), system.as_deref(), room);
    // every piece of both tracks, in the order they were spoken
    let mut pieces: Vec<(usize, &'static str, Role, Vec<f32>)> = Vec::new();
    for (audio, role, track) in [(mic, mic_role, "mic"), (system, sys_role, "system")] {
        if let (Some(a), Some(r)) = (audio, role) {
            let track = if r == Role::Voices && track == "mic" { "room" } else { track };
            pieces.extend(cut(&a).into_iter().map(|(at, p)| (at, track, r, p)));
        }
    }
    pieces.sort_by_key(|p| p.0);
    let total: usize = pieces.iter().map(|p| p.3.len()).sum();
    progress.total.store((total / crate::SAMPLE_RATE) as u64, Ordering::Relaxed);
    progress.done.store(0, Ordering::Relaxed);

    let started = Instant::now();
    let t = Transcriber::start_full(&opts.model, &opts.language, &opts.vocabulary, &opts.engine, opts.vad);
    t.limit_speakers(opts.speakers);
    let mut speaker_map: Vec<Option<usize>> = Vec::new();
    let mut queue: VecDeque<_> = pieces.into();
    let mut tracks: VecDeque<&'static str> = VecDeque::new();
    let mut out = Outcome {
        trace: SessionTrace {
            version: env!("CARGO_PKG_VERSION").to_string(),
            language: opts.language.clone(),
            engine: opts.engine.clone(),
            model: opts.model_id.clone(),
            vocabulary: crate::transcribe::vocabulary_terms(&opts.vocabulary).len(),
            ..Default::default()
        },
        ..Default::default()
    };
    let mut done_samples = 0f32;
    let mut finished = false;
    loop {
        // keep a few pieces ahead of the transcriber, then ask for the end
        while tracks.len() < AHEAD {
            let Some((_, track, role, p)) = queue.pop_front() else { break };
            tracks.push_back(track);
            match role {
                Role::Me => t.push_mic(p, &opts.me, &opts.others),
                Role::Voices => t.push_remote(p, &opts.others),
                Role::Plain => t.push(p),
            }
        }
        if queue.is_empty() && !finished {
            t.finish_without_learning();
            finished = true;
        }
        if progress.cancel.load(Ordering::Relaxed) {
            return Err("cancelled".into());
        }
        match t.events.recv_timeout(Duration::from_millis(200)) {
            Ok(Event::Chunk(mut c)) => {
                c.track = tracks.pop_front().unwrap_or("mixed").to_string();
                done_samples += c.secs;
                progress.done.store(done_samples as u64, Ordering::Relaxed);
                out.trace.chunks.push(c);
            }
            Ok(Event::Text(x)) => out.lines.push(x),
            Ok(Event::Ready | Event::Suggest(..) | Event::Prints(_)) => {}
            Ok(Event::Speakers(m)) => speaker_map = m,
            Ok(Event::Note(what)) => out.trace.events.push(crate::trace::EventTrace { at: done_samples, what }),
            Ok(Event::Done) => break,
            Ok(Event::Failed(e)) => return Err(e),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(_) => return Err("the transcription stopped unexpectedly".into()),
        }
    }
    let (lines, doubles) = crate::lines::tidy(std::mem::take(&mut out.lines), &opts.me, &opts.others, &speaker_map);
    out.lines = lines;
    if doubles > 0 {
        out.trace.events.push(crate::trace::EventTrace {
            at: done_samples,
            what: format!("{doubles} line(s) heard on both tracks kept once"),
        });
    }
    out.trace.seconds = started.elapsed().as_secs();
    out.trace.audio = audio.to_vec();
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_track_is_handed_over_the_way_it_was_recorded() {
        let loud = vec![0.1f32; 10];
        let quiet = vec![0.0f32; 10];
        // the microphone is told apart by voice in both cases: a silent system track just adds nothing
        assert_eq!(roles(Some(&loud), Some(&quiet), false), (Some(Role::Me), Some(Role::Voices)));
        assert_eq!(roles(Some(&loud), Some(&loud), false), (Some(Role::Me), Some(Role::Voices)));
        assert_eq!(roles(Some(&loud), None, true), (Some(Role::Voices), None));
        assert_eq!(roles(Some(&loud), None, false), (Some(Role::Plain), None));
        assert_eq!(roles(None, Some(&quiet), false), (None, Some(Role::Voices)));
    }

    #[test]
    fn a_track_is_cut_like_live_and_nothing_is_lost() {
        let sr = crate::SAMPLE_RATE;
        // 70 s of a tone with a pause every 8 s
        let audio: Vec<f32> =
            (0..70 * sr).map(|i| if (i / sr) % 8 == 7 { 0.0 } else { 0.2 * ((i as f32) * 0.05).sin() }).collect();
        let pieces = cut(&audio);
        assert!(pieces.len() >= 3);
        assert_eq!(pieces.iter().map(|p| p.1.len()).sum::<usize>(), audio.len());
        assert!(pieces.windows(2).all(|w| w[0].0 + w[0].1.len() == w[1].0));
        assert!(pieces.iter().rev().skip(1).all(|p| p.1.len() <= 25 * sr));
    }

    #[test]
    fn a_recording_without_audio_is_refused() {
        let dir = std::env::temp_dir().join(format!("nc-replay-{}", std::process::id()));
        let r = run(&dir, &["1-mic.wav".to_string()], false, &Options::default(), &Progress::default());
        assert!(r.unwrap_err().contains("no audio"));
    }

    #[test]
    fn the_files_named_by_the_trace_are_used_and_silence_is_skipped() {
        let dir = std::env::temp_dir().join(format!("nc-replay-names-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // the recording is the third one saved: its files are not "1-..." and a trace with two saves must not matter
        let mut w = crate::wav::WavWriter::create(&dir.join("3-mic.wav")).unwrap();
        w.write(&vec![0.0f32; crate::SAMPLE_RATE * 2]).unwrap();
        drop(w);
        let r = run(&dir, &["3-mic.wav".to_string()], false, &Options::default(), &Progress::default());
        assert!(r.unwrap_err().contains("silence"), "a silent track is not transcribed");
        assert!(is_silent(&vec![0.0005; 5000]) && !is_silent(&vec![0.2; 5000]));
    }
}
