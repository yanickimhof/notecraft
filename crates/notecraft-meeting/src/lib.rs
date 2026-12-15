//! Meeting notes: records the microphone and turns speech into text on this Mac with Whisper.
//! Nothing here talks to the network except the one-time download of a speech model.

pub mod audio;
pub mod book;
pub mod chunker;
pub mod diarize;
pub mod lines;
pub mod models;
pub mod names;
pub mod ocr;
pub mod permission;
pub mod replay;
#[cfg(target_os = "macos")]
pub mod speaker_net;
pub mod speech;
pub mod trace;
pub mod transcribe;
pub mod voice;
pub mod wav;

pub use audio::{input_devices, Recorder, Source};
pub use models::{WhisperModel, MODELS};
pub use transcribe::{split_time, time_tag, Event, Transcriber};

/// Sample rate Whisper expects.
pub const SAMPLE_RATE: usize = 16_000;
