//! Meeting notes in the app. A `/meeting` block records the microphone, shows the transcript
//! as it is written (Whisper runs on this Mac), then turns it into notes with the chosen AI engine
//! and note template. The transcript and the notes are ordinary blocks in the page.

use crate::app::{NcApp, Target};
use crate::i18n::{both, tr};
use eframe::egui;
use notecraft_ai::{AiError, Engine, Timeouts};
use notecraft_core::blocks::{self, Block};
use notecraft_core::BlockKind;
use notecraft_meeting::permission::{self, MicAccess};
use notecraft_meeting::replay;
use notecraft_meeting::trace::{self, ChunkTrace, EventTrace, Levels, NotesTrace, SessionTrace, Trace};
use notecraft_meeting::wav::WavWriter;
use notecraft_meeting::{chunker, models, transcribe::Event, Recorder, Transcriber, WhisperModel, MODELS};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::ops::Range;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Saved with the preferences.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct MeetingPrefs {
    /// Speech model id (see `notecraft_meeting::MODELS`).
    pub model: String,
    /// "auto", "en" or "fr".
    pub language: String,
    /// Note template key (see `notecraft_ai::NOTE_TEMPLATES`).
    pub template: String,
    /// Name of the microphone to use ("" = the system default).
    pub microphone: String,
    /// What to record: "mic", "system" (what the Mac plays, for video calls) or "both".
    pub source: String,
    /// Instructions used by the "custom" template.
    pub custom: String,
    /// Write the notes as soon as the recording stops.
    pub auto_notes: bool,
    /// Names, projects and jargon the speech model should spell right (commas or lines).
    pub vocabulary: String,
    /// The example templates have been written once (never again, whatever is deleted or reset).
    pub notes_seeded: bool,
    /// Writing the templates failed this session: do not try again at every frame.
    #[serde(skip)]
    pub seed_failed: bool,
    /// Speech engine: "auto" (Parakeet for English when it is downloaded), "whisper" or "parakeet".
    pub engine: String,
    /// One microphone in a room: tell the voices apart ("Speaker 1", "Speaker 2"...) instead of one "Me".
    pub room_voices: bool,
    /// Keep the audio of each meeting on this Mac for `AUDIO_DAYS` days, to check it or transcribe it again.
    pub keep_audio: bool,
    /// Notes written by the AI engine; off: the transcript alone, no AI at all for meetings.
    pub notes_ai: bool,
    /// Let Whisper skip silence and noise with the voice activity model, once it is downloaded.
    pub vad: bool,
    /// How the meeting is held: "auto", "headset" (a video call with a headset), "room" (people around one
    /// microphone) or "hybrid" (a room and a video call). It sets the source and the room voices.
    pub situation: String,
    /// Keep the voices of people named in meetings on this Mac (no audio), to offer their names next time.
    pub remember_voices: bool,
    /// Version of these settings; missing in files written before 0.8.0 (then 0), see `upgrade`.
    #[serde(default)]
    pub rev: u32,
}

/// Current version of the meeting settings.
const PREFS_REV: u32 = 5;

/// Whether the notes are written as soon as a recording stops. Never with an engine that is not on this Mac:
/// a transcript leaves it only when the person clicks.
fn writes_by_itself(p: &MeetingPrefs, leaves_this_mac: bool) -> bool {
    p.notes_ai && p.auto_notes && !leaves_this_mac
}

impl MeetingPrefs {
    /// Brings settings saved by an older version up to date: from 0.8.0, meetings record the microphone and
    /// the system audio by default (macOS asks once for the system audio, then remembers).
    pub fn upgrade(&mut self) {
        if self.rev < 1 && self.source == "mic" {
            self.source = "both".into();
        }
        // the two smallest speech models are no longer offered: take the best one that is already here
        if self.rev < 2 && matches!(self.model.as_str(), "base" | "small") {
            self.model = ["turbo-f16", "large-f16", "turbo"]
                .into_iter()
                .find(|id| WhisperModel::by_id(id).is_some_and(WhisperModel::installed))
                .unwrap_or("turbo-f16")
                .to_string();
        }
        // these stopped being settings: whatever was chosen before goes back to what works for everyone.
        // Never what concerns privacy: AI notes and kept audio stay off for whoever switched them off.
        if self.rev < 5 {
            let d = MeetingPrefs::default();
            self.language = d.language;
            self.situation = d.situation;
            self.source = d.source;
            self.room_voices = d.room_voices;
            self.vad = d.vad;
        }
        self.rev = PREFS_REV;
    }
}

/// The most voices to find besides the person recording: with their own track (`own_track`), the list of
/// attendees holds them too. 0 stays 0 (no list on the page).
fn other_voices(attendees: usize, own_track: bool) -> usize {
    if own_track && attendees > 1 {
        attendees - 1
    } else {
        attendees
    }
}

/// How long the audio of a meeting is kept on this Mac.
pub const AUDIO_DAYS: u64 = 30;

impl Default for MeetingPrefs {
    fn default() -> Self {
        MeetingPrefs {
            model: "turbo-f16".into(),
            language: "auto".into(),
            template: "summary".into(),
            microphone: String::new(),
            source: "both".into(),
            custom: String::new(),
            auto_notes: true,
            vocabulary: String::new(),
            engine: "auto".into(),
            room_voices: false,
            keep_audio: true,
            notes_ai: true,
            vad: true,
            situation: "auto".into(),
            remember_voices: true,
            rev: PREFS_REV,
            notes_seeded: false,
            seed_failed: false,
        }
    }
}

/// What the card of a meeting block can ask for.
#[derive(Debug, Clone, PartialEq)]
pub enum MeetingAction {
    Start(u64),
    Stop,
    DownloadModel,
    /// Download the Parakeet engine (several files, about 670 MB).
    DownloadParakeet,
    /// Download the voice activity model (Silero, under 1 MB).
    DownloadVad,
    /// Open the window where the person reads sentences so the app learns their voice.
    EnrollVoice,
    /// Download the speaker model (about 27 MB).
    DownloadSpeaker,
    CancelDownload,
    /// Write (or rewrite) the notes of the meeting block from its transcript.
    Notes(u64),
    SetTemplate(String),
    /// Open the page that holds the note templates (creating it when needed).
    ManageTemplates,
    /// Put the meeting settings back to their defaults.
    ResetSettings,
    OpenMicSettings,
    OpenAudioSettings,
    SetMicrophone(String),
    /// Switch to this microphone and start again (offered when the first one only sent silence).
    UseMicrophone(String, u64),
    /// Give a speaker of the transcript another name: (meeting block, old name, new name).
    RenameSpeaker(u64, String, String),
    /// Show what really happened in this meeting: settings, engines, languages, levels, notes.
    Diagnostic(u64),
    /// Read the names of the participants from a screenshot (chosen in a file dialog, read on this Mac).
    ReadCapture(u64),
    /// The same, for an image dropped on the card.
    ReadCaptureFile(u64, std::path::PathBuf),
    /// Take a name off the "Participants:" line of the page.
    RemovePerson(u64, String),
    /// Add a name to the "Participants:" line, or rename one (the old name first).
    SetPerson(u64, Option<String>, String),
    /// The names found in a screenshot, back from the worker thread.
    Captured(u64, Vec<String>),
    /// Write the notes again with the other kind of engine: "local" (a model on this Mac) or "cloud".
    NotesWith(u64, String),
    /// A voice of the meeting being recorded is this person: (meeting block, label, name).
    NameVoice(u64, String, String),
    /// Erase the whole voice book.
    EraseVoices,
}

/// What the editor shows on the card, copied each frame.
#[derive(Debug, Clone, Default)]
pub struct View {
    /// Block being recorded, its loudness, time so far and whether the speech model is loaded.
    pub recording: Option<(u64, f32, Duration, bool)>,
    pub finishing: Option<u64>,
    pub writing: Option<(u64, String)>,
    /// Download progress 0..1 with the model name.
    pub download: Option<(String, f32)>,
    pub model_ready: bool,
    pub model_label: String,
    pub model_mb: u32,
    pub template: String,
    /// Note templates written by the user (key, title).
    pub custom_templates: Vec<(String, String)>,
    pub error: Option<String>,
    /// The error is about the microphone permission: offer a shortcut to the macOS settings.
    pub mic_help: bool,
    /// Same for the system audio permission.
    pub audio_help: bool,
    /// The microphone that only sent silence, so the card can offer the others.
    pub silent_device: Option<String>,
    /// Microphones this Mac offers, the system default among them, and the one chosen ("" = default).
    pub mics: Vec<String>,
    pub default_mic: Option<String>,
    pub microphone: String,
    pub source: String,
    /// Whether voices are kept.
    pub remember_voices: bool,
    /// People of the meeting being recorded, one bubble each.
    pub bubbles: Vec<BubbleView>,
    /// Names expected on the page that no voice has taken yet.
    pub free_names: Vec<String>,
    /// Names offered for voices: (label, name), from the voice book and from what people say.
    pub guesses: Vec<(String, String)>,
    /// People in the voice book.
    pub book_size: usize,
    /// The notes will be written by a cloud engine (the transcript itself always stays on this Mac).
    pub notes_cloud: bool,
}

/// One person of the meeting being recorded.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BubbleView {
    /// The label to rename: the speaker name in the transcript.
    pub key: String,
    pub shown: String,
    /// 0: expected, not heard yet; 1: heard and named; 2: heard, still "Speaker N".
    pub kind: u8,
    pub speaking: bool,
}

/// How long a bubble stays lit after its voice was last heard.
const SPEAKING_SECS: f32 = 6.0;

/// The speaker of each line of a piece of transcript ("[12:31] Speaker 2 : hello").
fn labels_in(text: &str) -> Vec<String> {
    text.split('\n')
        .filter_map(|l| notecraft_meeting::split_time(l).1.split_once(" : ").map(|(w, _)| w.trim().to_string()))
        .filter(|w| !w.is_empty() && w.chars().count() <= 40)
        .collect()
}

/// The same piece of transcript with the voices that were named while recording called by their names.
fn relabel(text: &str, names: &[(String, String)]) -> String {
    if names.is_empty() {
        return text.to_string();
    }
    text.split('\n')
        .map(|l| {
            let (time, body) = notecraft_meeting::split_time(l);
            match body.split_once(" : ") {
                Some((who, rest)) => match names.iter().find(|(old, _)| old == who.trim()) {
                    Some((_, new)) => match time {
                        Some(t) => format!("{t} {new} : {rest}"),
                        None => format!("{new} : {rest}"),
                    },
                    None => l.to_string(),
                },
                None => l.to_string(),
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

struct Session {
    target: Target,
    block: u64,
    recorder: Option<Recorder>,
    transcriber: Transcriber,
    pending: Vec<f32>,
    /// Audio of the other people (system), kept apart from `pending` (the microphone) when both are recorded.
    pending_sys: Vec<f32>,
    /// Both sources are recorded: each piece of transcript says who spoke.
    split: bool,
    /// Only the other people are recorded (system audio): their voices are told apart and numbered.
    remote_only: bool,
    me: String,
    others: String,
    parts: Vec<String>,
    /// Who each voice number is in the end, sent when the recording is over.
    speaker_map: Vec<Option<usize>>,
    ready: bool,
    finishing: bool,
    started: Instant,
    loudest: f32,
    /// Loudest the microphone and the system audio have been (both sources recorded).
    /// The user was told that the system audio is silent.
    sys_warned: bool,
    /// The Mac plays nothing, so the voices of the room are told apart on the microphone.
    room_mode: bool,
    device: String,
    /// Id of the meeting block, its trace for this recording, and the track of each piece sent to the
    /// transcriber that has not been reported back yet (in order).
    key: String,
    trace: SessionTrace,
    tracks: VecDeque<&'static str>,
    /// The audio kept on this Mac, one file per track (none when switched off).
    wav_mic: Option<WavWriter>,
    wav_sys: Option<WavWriter>,
    /// Sums of squares and sample counts of the current ten-second window (microphone, system), and its start.
    window: (f64, usize, f64, usize, f32),
    /// People expected (names on the page), and the voices heard so far with when they were last heard.
    expected: Vec<String>,
    voices: Vec<(String, Option<Instant>)>,
    /// Names given to voices while recording: (label then, name). Applied to every later line.
    names: Vec<(String, String)>,
    /// Voice number (from 1) and the name it was given, to keep in the voice book at the end.
    bound: Vec<(usize, String)>,
    /// Names offered by the voice book (label, name) and by what people said.
    offers: Vec<(String, String)>,
    said: Vec<(String, String)>,
    /// The voice of each final number at the end of the meeting.
    prints: Vec<(usize, Vec<f32>, f32)>,
}

impl Session {
    /// Sends a piece of microphone audio (or the only track) to the transcriber, labelled the way it should be.
    fn push_main(&mut self, chunk: Vec<f32>) {
        if self.split {
            self.tracks.push_back("mic");
            self.transcriber.push_mic(chunk, &self.me, &self.others);
        } else if self.remote_only {
            self.tracks.push_back(if self.trace.source == "system" { "system" } else { "room" });
            self.transcriber.push_remote(chunk, &self.others);
        } else {
            self.tracks.push_back("mic");
            self.transcriber.push(chunk);
        }
    }

    /// Sends a piece of system audio (both sources recorded) to the transcriber.
    fn push_system(&mut self, chunk: Vec<f32>) {
        self.tracks.push_back("system");
        self.transcriber.push_remote(chunk, &self.others);
    }

    /// Keeps the new audio of each track (file and levels). `main` is the microphone, or the only track.
    fn keep(&mut self, main: &[f32], system: &[f32]) {
        let main_is_system = !self.split && self.trace.source == "system";
        let (mic, sys) = if main_is_system { (&[][..], main) } else { (main, system) };
        for (w, a) in [(&mut self.wav_mic, mic), (&mut self.wav_sys, sys)] {
            if let Some(file) = w {
                if !a.is_empty() && file.write(a).is_err() {
                    *w = None; // the disk is full or the folder is gone: stop keeping, never stop the meeting
                }
            }
        }
        let sq = |a: &[f32]| a.iter().map(|x| (*x as f64) * (*x as f64)).sum::<f64>();
        self.window.0 += sq(mic);
        self.window.1 += mic.len();
        self.window.2 += sq(sys);
        self.window.3 += sys.len();
        let secs = self.window.1.max(self.window.3) as f32 / notecraft_meeting::SAMPLE_RATE as f32;
        if secs >= 10.0 {
            let (ms, mn, ss, sn, at) = self.window;
            let rms = |sum: f64, n: usize| if n == 0 { 0.0 } else { (sum / n as f64).sqrt() as f32 };
            self.trace.levels.push(Levels { at, mic: rms(ms, mn), system: rms(ss, sn) });
            self.window = (0.0, 0, 0.0, 0, at + secs);
        }
    }

    /// A voice was heard now.
    fn hear(&mut self, label: &str) {
        let now = Some(Instant::now());
        match self.voices.iter_mut().find(|v| v.0 == label) {
            Some(v) => v.1 = now,
            None => self.voices.push((label.to_string(), now)),
        }
    }

    /// Gives a voice a name: the lines so far and the ones to come, the bubble, and a trace for the voice book.
    fn name_voice(&mut self, label: &str, name: &str) {
        let name = name.trim();
        if name.is_empty() || name == label {
            return;
        }
        self.names.retain(|(old, _)| old != label);
        self.names.push((label.to_string(), name.to_string()));
        let one = [(label.to_string(), name.to_string())];
        for p in &mut self.parts {
            *p = relabel(p, &one);
        }
        if let Some(i) = self.voices.iter().position(|v| v.0 == label) {
            let heard = self.voices[i].1;
            self.voices.remove(i);
            match self.voices.iter_mut().find(|v| v.0 == name) {
                Some(v) => v.1 = v.1.max(heard),
                None => self.voices.insert(i.min(self.voices.len()), (name.to_string(), heard)),
            }
        }
        if let Some(n) = label.rsplit_once(' ').and_then(|(_, n)| n.parse::<usize>().ok()) {
            self.bound.retain(|(k, _)| *k != n);
            self.bound.push((n, name.to_string()));
        }
        self.offers.retain(|(l, n)| l != label && !n.eq_ignore_ascii_case(name));
        self.said.retain(|(l, n)| l != label && !n.eq_ignore_ascii_case(name));
    }

    /// One bubble per voice heard, then one per person expected that nobody has taken yet.
    fn bubbles(&self) -> Vec<BubbleView> {
        let mut out: Vec<BubbleView> = self
            .voices
            .iter()
            .map(|(l, t)| BubbleView {
                key: l.clone(),
                shown: l.clone(),
                kind: if notecraft_meeting::names::is_numbered(l) { 2 } else { 1 },
                speaking: t.is_some_and(|t| t.elapsed().as_secs_f32() < SPEAKING_SECS),
            })
            .collect();
        for n in self.free_names() {
            out.push(BubbleView { key: n.clone(), shown: n, kind: 0, speaking: false });
        }
        out
    }

    fn free_names(&self) -> Vec<String> {
        self.expected.iter().filter(|n| !self.voices.iter().any(|v| v.0.eq_ignore_ascii_case(n))).cloned().collect()
    }

    /// Names to offer: from the voice book first, then from what people said, only for voices not named yet.
    fn guesses(&self) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = Vec::new();
        for (l, n) in self.offers.iter().chain(self.said.iter()) {
            let free = self.expected.is_empty() || self.expected.iter().any(|e| e.eq_ignore_ascii_case(n));
            if free
                && self.voices.iter().any(|v| &v.0 == l)
                && !out.iter().any(|(ol, on)| ol == l || on.eq_ignore_ascii_case(n))
            {
                out.push((l.clone(), n.clone()));
            }
        }
        out
    }

    fn note(&mut self, what: &str) {
        self.trace.events.push(EventTrace { at: self.started.elapsed().as_secs_f32(), what: what.to_string() });
    }

    /// Adds this recording to the meeting's trace on disk, or brings the one already saved up to date.
    fn save_trace(&mut self) {
        self.trace.seconds = self.started.elapsed().as_secs();
        let mut t = Trace::load(&self.key).unwrap_or_default();
        t.put_session(self.trace.clone());
        if let Err(e) = t.save(&self.key) {
            notecraft_core::log::error(&format!("meeting: could not save the trace: {e}"));
        }
    }
}

/// What the Diagnostic window shows and the new transcription it can run.
pub struct Diagnostic {
    key: String,
    target: Target,
    block: u64,
    report: String,
    /// Recordings to transcribe again (the audio files of each), and whether each was a room heard on the microphone.
    recordings: Vec<(Vec<String>, bool)>,
    /// Recordings whose audio was not kept.
    missing: usize,
    engine: String,
    language: String,
    model: String,
    job: Option<ReplayJob>,
    result: Option<ReplayResult>,
    error: Option<String>,
}

/// What a new transcription sends back: the recordings done and the problems of the others, or why all failed.
type ReplayMsg = Result<(Vec<replay::Outcome>, Vec<String>), String>;

struct ReplayJob {
    progress: Arc<replay::Progress>,
    /// Recording being done, out of how many.
    part: Arc<std::sync::atomic::AtomicUsize>,
    /// The recordings transcribed again, and what went wrong with the others.
    rx: Receiver<ReplayMsg>,
}

struct ReplayResult {
    lines: Vec<String>,
    table: String,
}

struct NotesJob {
    target: Target,
    block: u64,
    engine_label: String,
    /// For the trace: the meeting's id, where the notes were written ("local" or "cloud"), when it began.
    key: String,
    mode: &'static str,
    started: (String, Instant),
    /// Which step a long meeting is at (reading part 3 of 9...).
    progress: Arc<notecraft_ai::pipeline::Progress>,
    /// The notes, the number of parts read and of items flagged as not found in the transcript.
    rx: Receiver<Result<(String, usize, usize), AiError>>,
}

struct DownloadJob {
    label: String,
    done: Arc<AtomicU64>,
    total: Arc<AtomicU64>,
    cancel: Arc<AtomicBool>,
    rx: Receiver<Result<(), String>>,
}

/// When the note templates were last read, and what was read.
type TemplateCache = (Instant, Vec<(String, String)>);

#[derive(Default)]
pub struct MeetingState {
    session: Option<Session>,
    notes: Option<NotesJob>,
    download: Option<DownloadJob>,
    /// The model to keep once it is downloaded: the other speech models are then deleted.
    /// The download of the meeting models that is under way, asked for from the settings.
    pub(crate) installing: Option<&'static str>,
    pub error: Option<String>,
    pub mic_help: bool,
    pub audio_help: bool,
    silent_device: Option<String>,
    /// Recording was asked for and waits for a model download or a macOS permission answer.
    start_after: Option<(u64, Instant)>,
    mics: Vec<String>,
    default_mic: Option<String>,
    mics_checked: Option<Instant>,
    /// The note templates, re-read from the workspace at most once a second.
    tpl_cache: std::cell::RefCell<Option<TemplateCache>>,
    /// The Diagnostic window of a meeting, with its new transcription when one was asked for.
    pub diagnostic: Option<Diagnostic>,
    /// The window where the person reads sentences aloud so the app learns their voice.
    pub enroll: Option<Enroll>,
    /// People in the voice book, read once and again after a change.
    book_cache: std::cell::Cell<Option<usize>>,
    /// A screenshot being read on a worker thread: the block it is for and where the names arrive.
    capture: Option<(u64, std::sync::mpsc::Receiver<Vec<String>>)>,
}

impl MeetingState {
    /// Recording, or writing into a page: the vault must not lock under it.
    pub fn busy(&self) -> bool {
        self.session.is_some() || self.notes.is_some() || self.diagnostic.is_some()
    }

    /// The count of people in the voice book is read again at the next frame.
    pub fn book_cache_reset(&self) {
        self.book_cache.set(None);
    }
}

/// Learning the voice of the person recording from sentences they read aloud (like "Hey Siri").
pub struct Enroll {
    recorder: Option<Recorder>,
    heard: Vec<f32>,
    started: Instant,
    job: Option<std::sync::mpsc::Receiver<Result<notecraft_meeting::voice::MyVoice, String>>>,
    error: Option<String>,
    done: bool,
}

/// Seconds of reading before the voice can be learnt (the speech itself must reach `ENROLL_SECS`).
const ENROLL_MIN_SECS: u64 = 25;

// ------------------------------------------------------------ pure helpers

/// Where the transcript and the notes of the meeting block at `i` are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Located {
    /// Index of the "Transcript" toggle that belongs to this meeting.
    pub transcript: Option<usize>,
    /// Blocks between the meeting block and its transcript: the notes (empty when there are none).
    pub notes: Range<usize>,
}

fn is_transcript_title(text: &str) -> bool {
    let t = text.trim().to_lowercase();
    let (en, fr) = both("meeting_transcript");
    t == en.to_lowercase() || t == fr.to_lowercase()
}

/// Finds the transcript toggle after the meeting block at `i` (before the next meeting block).
pub fn locate(blocks: &[Block], i: usize) -> Located {
    let depth = blocks[i].depth;
    for (j, b) in blocks.iter().enumerate().skip(i + 1) {
        if b.kind == BlockKind::Meeting {
            break;
        }
        if matches!(b.kind, BlockKind::Toggle { .. }) && b.depth == depth && is_transcript_title(&b.text) {
            return Located { transcript: Some(j), notes: i + 1..j };
        }
    }
    Located { transcript: None, notes: i + 1..i + 1 }
}

/// The toggle that holds a meeting's transcript.
fn is_transcript_block(b: &Block) -> bool {
    matches!(b.kind, BlockKind::Toggle { .. }) && is_transcript_title(&b.text)
}

/// The transcript text under the toggle at `j`: one paragraph per piece.
fn transcript_text(blocks: &[Block], j: usize) -> String {
    let end = blocks::subtree_end(blocks, j);
    blocks[j + 1..end].iter().map(|b| b.text.trim()).filter(|t| !t.is_empty()).collect::<Vec<_>>().join("\n\n")
}

/// A speaker name must stay short and plain, so that a line "Name : text" is never mistaken for
/// ordinary prose ("Attention : the budget...").
fn valid_speaker(name: &str) -> bool {
    let n = name.trim();
    !n.is_empty()
        && n.chars().count() <= 30
        && n.split_whitespace().count() <= 4
        && !n.contains('\n')
        && !n.contains(" : ")
}

/// The name in front of a transcript paragraph: "Speaker 2 : hello" gives "Speaker 2".
fn speaker_of(text: &str) -> Option<&str> {
    // a line may start with the time it was said: "[12:31] Speaker 2 : hello"
    let (_, text) = notecraft_meeting::split_time(text);
    let (label, rest) = text.split_once(" : ")?;
    let label = label.trim();
    (valid_speaker(label) && !rest.trim().is_empty()).then_some(label)
}

/// The names the app gives by itself: "Me" / "Moi" and "Speaker N" / "Interlocuteur N".
fn is_default_speaker(label: &str) -> bool {
    let (me_en, me_fr) = both("speaker_me");
    if [me_en, me_fr].iter().any(|m| m.eq_ignore_ascii_case(label)) {
        return true;
    }
    let (o_en, o_fr) = both("speaker_others");
    [o_en, o_fr].iter().any(|o| {
        label
            .strip_prefix(*o)
            .and_then(|r| r.strip_prefix(' '))
            .is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
    })
}

/// The speakers of the transcript under the toggle at `j`, in order of first appearance. A name counts
/// when the app gave it, or when it opens at least two paragraphs (a name you typed yourself).
pub fn speakers(blocks: &[Block], j: usize) -> Vec<String> {
    let end = blocks::subtree_end(blocks, j);
    let labels: Vec<&str> = blocks[j + 1..end].iter().filter_map(|b| speaker_of(&b.text)).collect();
    let mut out: Vec<String> = Vec::new();
    for l in &labels {
        if out.iter().any(|o| o == l) {
            continue;
        }
        if is_default_speaker(l) || labels.iter().filter(|x| *x == l).count() >= 2 {
            out.push((*l).to_string());
        }
    }
    out
}

/// Gives a speaker another name in every paragraph of the transcript under `j`; returns how many
/// paragraphs changed. A name already in use merges the two speakers. Invalid names change nothing.
pub fn rename_speaker(blocks: &mut [Block], j: usize, old: &str, new: &str) -> usize {
    let new = new.trim();
    if new == old || !valid_speaker(new) {
        return 0;
    }
    let end = blocks::subtree_end(blocks, j);
    let mut n = 0;
    for b in &mut blocks[j + 1..end] {
        if speaker_of(&b.text) == Some(old) {
            let (time, body) = notecraft_meeting::split_time(&b.text);
            let rest = body.split_once(" : ").map(|(_, r)| r.to_string()).unwrap_or_default();
            b.text = match time {
                Some(t) => format!("{t} {new} : {rest}"),
                None => format!("{new} : {rest}"),
            };
            n += 1;
        }
    }
    n
}

/// Loudness above which the system audio counts as playing something.
const SYSTEM_SOUND: f32 = 0.002;

/// Whether, in a recording of both sources, the meeting is heard through the room right now: over the last
/// 30 seconds (three ten-second windows) the Mac played nothing while the microphone heard people. Some(false)
/// when the Mac plays sound again; None while it cannot be told yet. Looked at again all along the meeting.
fn room_heard(levels: &[Levels]) -> Option<bool> {
    let last = levels.last()?;
    if last.system >= SYSTEM_SOUND {
        return Some(false);
    }
    let recent = &levels[levels.len().saturating_sub(3)..];
    (recent.len() == 3 && recent.iter().all(|l| l.system < SYSTEM_SOUND) && recent.iter().any(|l| l.mic > 0.01))
        .then_some(true)
}

/// "22 Nov 2026 23:40", local time.
fn now_label() -> String {
    let z = jiff::Zoned::now();
    z.strftime("%d %b %Y %H:%M").to_string()
}

fn mmss(d: Duration) -> String {
    let s = d.as_secs();
    format!("{:02}:{:02}", s / 60, s % 60)
}

impl NcApp {
    pub(crate) fn meeting_model(&self) -> &'static WhisperModel {
        WhisperModel::by_id(&self.prefs.meeting.model)
            .or_else(|| WhisperModel::by_id("turbo-f16"))
            .unwrap_or(&MODELS[MODELS.len() - 1])
    }

    /// People in the voice book (read once, again after a change).
    pub fn voice_book_size(&self) -> usize {
        let m = &self.meeting;
        m.book_cache.get().unwrap_or_else(|| {
            let n = notecraft_meeting::book::Book::load().entries.len();
            m.book_cache.set(Some(n));
            n
        })
    }

    pub fn meeting_view(&self) -> View {
        let m = &self.meeting;
        let model = self.meeting_model();
        View {
            recording: m
                .session
                .as_ref()
                .filter(|s| !s.finishing)
                .map(|s| (s.block, s.recorder.as_ref().map_or(0.0, Recorder::level), s.started.elapsed(), s.ready)),
            finishing: m.session.as_ref().filter(|s| s.finishing).map(|s| s.block),
            writing: m.notes.as_ref().map(|n| {
                (
                    n.block,
                    match n.progress.label() {
                        Some(p) if n.progress.total.load(std::sync::atomic::Ordering::Relaxed) > 1 => {
                            format!("{} ({p})", n.engine_label)
                        }
                        _ => n.engine_label.clone(),
                    },
                )
            }),
            download: m.download.as_ref().map(|d| {
                let total = d.total.load(Ordering::Relaxed).max(1);
                (d.label.clone(), d.done.load(Ordering::Relaxed) as f32 / total as f32)
            }),
            model_ready: model.installed(),
            model_label: model.label.to_string(),
            model_mb: model.size_mb,
            template: self.effective_template(),
            custom_templates: self.cached_note_templates(),
            error: m.error.clone(),
            mic_help: m.mic_help,
            audio_help: m.audio_help,
            silent_device: m.silent_device.clone(),
            mics: m.mics.clone(),
            default_mic: m.default_mic.clone(),
            microphone: self.prefs.meeting.microphone.clone(),
            source: self.prefs.meeting.source.clone(),
            remember_voices: self.prefs.meeting.remember_voices,
            bubbles: m.session.as_ref().map(Session::bubbles).unwrap_or_default(),
            free_names: m.session.as_ref().map(Session::free_names).unwrap_or_default(),
            guesses: m.session.as_ref().map(Session::guesses).unwrap_or_default(),
            notes_cloud: self.prefs.ai.engine != crate::ai_panel::EngineChoice::Ollama
                && !self.prefs.ai.network_lockdown,
            book_size: if self.prefs.meeting.remember_voices {
                m.book_cache.get().unwrap_or_else(|| {
                    let n = notecraft_meeting::book::Book::load().entries.len();
                    m.book_cache.set(Some(n));
                    n
                })
            } else {
                0
            },
        }
    }

    /// The template to use, always one that exists: the stored choice when it is one of the person's transcription
    /// templates, otherwise the first of them (a built-in key such as the default one, or a page that is gone).
    /// Only when there is no transcription template at all does the built-in general summary stand in.
    pub fn effective_template(&self) -> String {
        let t = &self.prefs.meeting.template;
        let pages = self.cached_note_templates();
        match pages.first() {
            Some((first, _)) if t != "custom" && !pages.iter().any(|(k, _)| k == t) => first.clone(),
            _ => t.clone(),
        }
    }

    /// The note templates of the workspace, cached for a second (the meeting block asks at every frame).
    pub fn cached_note_templates(&self) -> Vec<(String, String)> {
        let mut c = self.meeting.tpl_cache.borrow_mut();
        if let Some((at, v)) = c.as_ref() {
            if at.elapsed() < Duration::from_secs(1) {
                return v.clone();
            }
        }
        let v = self.ws.as_ref().map(crate::app::note_templates).unwrap_or_default();
        *c = Some((Instant::now(), v.clone()));
        v
    }

    /// Re-reads the list of microphones now and then (headphones come and go).
    pub fn refresh_mics(&mut self) {
        if self.meeting.mics_checked.is_some_and(|t| t.elapsed() < Duration::from_secs(4)) {
            return;
        }
        let (list, default) = notecraft_meeting::input_devices();
        self.meeting.mics = list;
        self.meeting.default_mic = default;
        self.meeting.mics_checked = Some(Instant::now());
    }

    pub fn meeting_busy(&self) -> bool {
        self.meeting.session.is_some()
            || self.meeting.notes.is_some()
            || self.meeting.download.is_some()
            || self.meeting.start_after.is_some()
    }

    /// Change the blocks of a page, open or not, and make sure the change is saved.
    fn edit_page(&mut self, target: &Target, f: impl FnOnce(&mut Vec<Block>)) -> bool {
        let ok = {
            let Some(ws) = self.ws.as_mut() else { return false };
            let Some(b) = NcApp::blocks_mut(ws, target) else { return false };
            f(b);
            true
        };
        if self.current.as_ref() == Some(target) {
            self.mark_dirty();
        } else if let (Some(ws), Target::Doc(d)) = (self.ws.as_mut(), target) {
            let _ = ws.save(d);
        }
        ok
    }

    pub fn meeting_action(&mut self, a: MeetingAction) {
        self.meeting.error = None;
        self.meeting.mic_help = false;
        self.meeting.audio_help = false;
        self.meeting.silent_device = None;
        match a {
            MeetingAction::OpenMicSettings => {
                crate::app::open_external("x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone")
            }
            MeetingAction::OpenAudioSettings => crate::app::open_external(
                "x-apple.systempreferences:com.apple.preference.security?Privacy_AudioCapture",
            ),
            MeetingAction::RenameSpeaker(block, old, new) => {
                let Some(target) = self.current.clone() else { return };
                self.edit_page(&target, |b| {
                    let Some(i) = b.iter().position(|x| x.id == block) else { return };
                    if let Some(j) = locate(b, i).transcript {
                        rename_speaker(b, j, &old, &new);
                    }
                });
            }
            MeetingAction::Diagnostic(block) => {
                let Some(target) = self.current.clone() else { return };
                let key = self
                    .ws
                    .as_mut()
                    .and_then(|ws| {
                        NcApp::blocks_mut(ws, &target)
                            .and_then(|b| b.iter().find(|x| x.id == block).map(|m| m.key.clone()))
                    })
                    .unwrap_or_default();
                let fr = self.prefs.lang == crate::i18n::Lang::Fr;
                let t = Trace::load(&key).unwrap_or_default();
                let dir = trace::meeting_dir(&key);
                let mut recordings = Vec::new();
                let mut missing = 0;
                for s in &t.sessions {
                    if s.audio.iter().any(|a| dir.join(a).exists()) {
                        recordings.push((s.audio.clone(), s.chunks.iter().any(|c| c.track == "room")));
                    } else {
                        missing += 1;
                    }
                }
                let mut report = trace::report(&t, fr);
                // one voice for nearly everything: probably several people told as one
                if let Some((who, share)) =
                    notecraft_meeting::lines::dominant_voice(&self.transcript_lines(&target, block))
                {
                    report.push_str(&format!(
                        "\n{}\n",
                        if fr {
                            format!("Attention : « {who} » porte {:.0} % de la parole. Plusieurs personnes ont sans doute été prises pour une seule voix : ne fiez pas aux noms et aux actions des notes sans vérifier.", share * 100.0)
                        } else {
                            format!("Warning: \"{who}\" carries {:.0}% of the speech. Several people were probably taken for one voice: check the names and the actions of the notes.", share * 100.0)
                        }
                    ));
                }
                let p = &self.prefs.meeting;
                self.meeting.diagnostic = Some(Diagnostic {
                    report,
                    key,
                    target,
                    block,
                    recordings,
                    missing,
                    engine: p.engine.clone(),
                    language: p.language.clone(),
                    model: self.meeting_model().id.to_string(),
                    job: None,
                    result: None,
                    error: None,
                });
            }
            MeetingAction::SetTemplate(t) => self.prefs.meeting.template = t,
            MeetingAction::ManageTemplates => {
                self.ensure_transcription_group();
                if let Some(id) = self.ws.as_ref().and_then(crate::app::notes_group) {
                    self.navigate(Target::Doc(notecraft_core::DocId::Page(id)));
                }
            }
            MeetingAction::ResetSettings => {
                // the example templates were written once: a reset never writes them again, and it picks the
                // first transcription template the person has rather than a built-in one
                let (seeded, failed) = (self.prefs.meeting.notes_seeded, self.prefs.meeting.seed_failed);
                self.prefs.meeting = MeetingPrefs::default();
                self.prefs.meeting.notes_seeded = seeded;
                self.prefs.meeting.seed_failed = failed;
                if let Some((key, _)) = self.cached_note_templates().into_iter().next() {
                    self.prefs.meeting.template = key;
                }
                self.meeting.error = None;
                self.toast = Some((self.t("meeting_reset_done").to_string(), Instant::now()));
                self.meeting.silent_device = None;
                self.meeting.mic_help = false;
                self.meeting.audio_help = false;
                // models installed in the meantime, and microphones plugged in, are found again
                self.ai.models_error = None;
                self.refresh_models();
                self.meeting.mics_checked = None;
            }
            MeetingAction::SetMicrophone(m) => self.prefs.meeting.microphone = m,
            MeetingAction::NameVoice(block, label, name) => {
                let Some(s) = self.meeting.session.as_mut().filter(|s| s.block == block) else { return };
                s.name_voice(&label, &name);
                let target = s.target.clone();
                self.edit_page(&target, |b| {
                    let Some(i) = b.iter().position(|x| x.id == block) else { return };
                    if let Some(j) = locate(b, i).transcript {
                        rename_speaker(b, j, &label, name.trim());
                    }
                });
            }
            MeetingAction::ReadCapture(block) | MeetingAction::ReadCaptureFile(block, _) => {
                let file = match &a {
                    MeetingAction::ReadCaptureFile(_, f) => f.clone(),
                    _ => {
                        let Some(f) = rfd::FileDialog::new()
                            .set_title(self.t("meeting_capture"))
                            .add_filter("image", &["png", "jpg", "jpeg", "heic", "tiff", "gif", "webp"])
                            .pick_file()
                        else {
                            return;
                        };
                        f
                    }
                };
                // text recognition takes a moment: it runs off the interface thread so the app never freezes
                if self.meeting.capture.is_some() {
                    return;
                }
                let (tx, rx) = std::sync::mpsc::channel();
                std::thread::spawn(move || {
                    let _ = tx.send(notecraft_meeting::ocr::read_names(&file));
                });
                self.meeting.capture = Some((block, rx));
                self.toast = Some((self.t("meeting_capture_reading").to_string(), Instant::now()));
            }
            MeetingAction::RemovePerson(block, name) => {
                let Some(target) = self.current.clone() else { return };
                self.edit_page(&target, |b| {
                    let Some(i) = b.iter().position(|x| x.id == block) else { return };
                    let Some(j) = (0..i).rev().find(|&j| {
                        let t = b[j].text.trim_start().to_lowercase();
                        matches!(b[j].kind, BlockKind::Paragraph) && t.starts_with("participants") && t.contains(':')
                    }) else {
                        return;
                    };
                    let Some((head, rest)) = b[j].text.split_once(':').map(|(h, r)| (h.to_string(), r.to_string()))
                    else {
                        return;
                    };
                    let left: Vec<String> = rest
                        .split(',')
                        .map(|n| n.trim().to_string())
                        .filter(|n| !n.is_empty() && !n.eq_ignore_ascii_case(&name))
                        .collect();
                    if left.is_empty() {
                        b.remove(j);
                    } else {
                        b[j].text = format!("{head}: {}", left.join(", "));
                    }
                });
            }
            MeetingAction::SetPerson(block, old, new) => {
                let Some(target) = self.current.clone() else { return };
                self.edit_page(&target, |b| {
                    let Some(i) = b.iter().position(|x| x.id == block) else { return };
                    let line = (0..i).rev().find(|&j| {
                        let t = b[j].text.trim_start().to_lowercase();
                        matches!(b[j].kind, BlockKind::Paragraph) && t.starts_with("participants") && t.contains(':')
                    });
                    match line {
                        Some(j) => {
                            let head = b[j].text.split_once(':').map(|(h, _)| h.to_string()).unwrap_or_default();
                            let rest = b[j].text.split_once(':').map(|(_, r)| r.to_string()).unwrap_or_default();
                            let mut all: Vec<String> =
                                rest.split(',').map(|n| n.trim().to_string()).filter(|n| !n.is_empty()).collect();
                            match old.as_ref().and_then(|o| all.iter().position(|n| n.eq_ignore_ascii_case(o))) {
                                Some(k) => all[k] = new.clone(),
                                None => {
                                    if !all.iter().any(|n| n.eq_ignore_ascii_case(&new)) {
                                        all.push(new.clone());
                                    }
                                }
                            }
                            b[j].text = format!("{head}: {}", all.join(", "));
                        }
                        None => {
                            let depth = b[i].depth;
                            b.insert(
                                i,
                                Block::new(BlockKind::Paragraph, format!("Participants: {new}")).with_depth(depth),
                            );
                        }
                    }
                });
                if let Some(s) = self.meeting.session.as_mut().filter(|s| s.block == block) {
                    if !s.expected.iter().any(|e| e.eq_ignore_ascii_case(&new)) {
                        s.expected.push(new.clone());
                    }
                }
            }
            MeetingAction::Captured(block, names) => {
                if names.is_empty() {
                    self.toast = Some((self.t("meeting_capture_none").to_string(), Instant::now()));
                    return;
                }
                let Some(target) = self.current.clone() else { return };
                let mut added: Vec<String> = Vec::new();
                self.edit_page(&target, |b| {
                    let Some(i) = b.iter().position(|x| x.id == block) else { return };
                    let line = (0..i).rev().find(|&j| {
                        let t = b[j].text.trim_start().to_lowercase();
                        matches!(b[j].kind, BlockKind::Paragraph) && t.starts_with("participants") && t.contains(':')
                    });
                    match line {
                        Some(j) => {
                            // the names of a new screenshot replace the old list, so a wrong picture is just replaced
                            let head = b[j].text.split_once(':').map(|(h, _)| h.to_string()).unwrap_or_default();
                            let mut all: Vec<String> = Vec::new();
                            for n in &names {
                                if !all.iter().any(|a| a.eq_ignore_ascii_case(n)) {
                                    all.push(n.clone());
                                    added.push(n.clone());
                                }
                            }
                            b[j].text = format!("{head}: {}", all.join(", "));
                        }
                        None => {
                            let depth = b[i].depth;
                            added = names.clone();
                            b.insert(
                                i,
                                Block::new(BlockKind::Paragraph, format!("Participants: {}", names.join(", ")))
                                    .with_depth(depth),
                            );
                        }
                    }
                });
                if let Some(s) = self.meeting.session.as_mut().filter(|s| s.block == block) {
                    for n in &added {
                        if !s.expected.iter().any(|e| e.eq_ignore_ascii_case(n)) {
                            s.expected.push(n.clone());
                        }
                    }
                }
                let msg = self.t("meeting_capture_added").replace("{n}", &added.len().to_string());
                self.toast = Some((msg, Instant::now()));
            }
            MeetingAction::EraseVoices => {
                let _ = notecraft_meeting::book::Book::erase();
                self.meeting.book_cache.set(None);
            }
            MeetingAction::UseMicrophone(m, block) => {
                self.prefs.meeting.microphone = m;
                self.start_meeting(block);
            }
            MeetingAction::DownloadModel => self.start_model_download(),
            MeetingAction::DownloadParakeet => self.start_parakeet_download(),
            MeetingAction::DownloadVad => self.start_vad_download(),
            MeetingAction::EnrollVoice => self.start_enroll(),
            MeetingAction::DownloadSpeaker => self.start_speaker_download(),
            MeetingAction::CancelDownload => {
                self.meeting.start_after = None;
                if let Some(d) = &self.meeting.download {
                    d.cancel.store(true, Ordering::Relaxed);
                }
            }
            MeetingAction::Start(block) => self.start_meeting(block),
            MeetingAction::Stop => self.stop_meeting(),
            MeetingAction::Notes(block) | MeetingAction::NotesWith(block, _) => {
                let engine = match &a {
                    MeetingAction::NotesWith(_, mode) => match self.engine_for(mode) {
                        Ok(e) => Some(e),
                        Err(key) => {
                            self.meeting.error = Some(self.t(key).into());
                            return;
                        }
                    },
                    _ => None,
                };
                if engine.is_none() && !self.prefs.meeting.notes_ai {
                    self.meeting.error = Some(self.t("meeting_notes_ai_off").into());
                    return;
                }
                let Some(target) = self.current.clone() else { return };
                let text = {
                    let Some(ws) = self.ws.as_mut() else { return };
                    let Some(blocks) = NcApp::blocks_mut(ws, &target) else { return };
                    let Some(i) = blocks.iter().position(|b| b.id == block) else { return };
                    locate(blocks, i).transcript.map(|j| transcript_text(blocks, j))
                };
                match text {
                    Some(t) if !t.trim().is_empty() => self.start_notes(target, block, t, engine),
                    _ => self.meeting.error = Some(self.t("meeting_no_transcript").into()),
                }
            }
        }
    }

    pub(crate) fn start_model_download(&mut self) {
        if self.meeting.download.is_some() {
            return;
        }
        let model = self.meeting_model();
        let (done, total, cancel) =
            (Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0)), Arc::new(AtomicBool::new(false)));
        let (d2, t2, c2) = (done.clone(), total.clone(), cancel.clone());
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let r = models::download(model, |d, t| {
                d2.store(d, Ordering::Relaxed);
                t2.store(t, Ordering::Relaxed);
                !c2.load(Ordering::Relaxed)
            });
            let _ = tx.send(r);
        });
        self.meeting.download = Some(DownloadJob { label: model.label.to_string(), done, total, cancel, rx });
    }

    fn start_speaker_download(&mut self) {
        if self.meeting.download.is_some() {
            return;
        }
        let (done, total, cancel) =
            (Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0)), Arc::new(AtomicBool::new(false)));
        let (d2, t2, c2) = (done.clone(), total.clone(), cancel.clone());
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let r = models::speaker_download(|d, t| {
                d2.store(d, Ordering::Relaxed);
                t2.store(t, Ordering::Relaxed);
                !c2.load(Ordering::Relaxed)
            });
            let _ = tx.send(r);
        });
        self.meeting.download = Some(DownloadJob { label: "Speakers".to_string(), done, total, cancel, rx });
    }

    fn start_vad_download(&mut self) {
        if self.meeting.download.is_some() {
            return;
        }
        let (done, total, cancel) =
            (Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0)), Arc::new(AtomicBool::new(false)));
        let (d2, t2, c2) = (done.clone(), total.clone(), cancel.clone());
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let r = models::vad_download(|d, t| {
                d2.store(d, Ordering::Relaxed);
                t2.store(t, Ordering::Relaxed);
                !c2.load(Ordering::Relaxed)
            });
            let _ = tx.send(r);
        });
        self.meeting.download = Some(DownloadJob { label: "VAD".to_string(), done, total, cancel, rx });
    }

    fn start_parakeet_download(&mut self) {
        if self.meeting.download.is_some() {
            return;
        }
        let (done, total, cancel) =
            (Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0)), Arc::new(AtomicBool::new(false)));
        let (d2, t2, c2) = (done.clone(), total.clone(), cancel.clone());
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let r = models::parakeet_download(|d, t| {
                d2.store(d, Ordering::Relaxed);
                t2.store(t, Ordering::Relaxed);
                !c2.load(Ordering::Relaxed)
            });
            let _ = tx.send(r);
        });
        self.meeting.download = Some(DownloadJob { label: "Parakeet".to_string(), done, total, cancel, rx });
    }

    fn start_meeting(&mut self, block: u64) {
        if self.meeting.session.is_some() {
            self.meeting.error = Some(self.t("meeting_busy").into());
            return;
        }
        let model = self.meeting_model();
        if !model.installed() {
            // One click: download the model, then start by itself.
            self.meeting.start_after = Some((block, Instant::now()));
            self.start_model_download();
            return;
        }
        let Some(target) = self.current.clone() else { return };
        let source = notecraft_meeting::Source::from_id(&self.prefs.meeting.source);
        // System audio has its own permission, which macOS asks for by itself; only the microphone needs this.
        match if source.uses_mic() { permission::status() } else { MicAccess::Authorized } {
            MicAccess::Authorized => {}
            MicAccess::NotDetermined => {
                // macOS shows its own window; the person clicks Start again once they have answered.
                // macOS shows its own window; recording starts by itself once it is answered.
                permission::request();
                self.meeting.start_after = Some((block, Instant::now()));
                self.meeting.error = Some(self.t("meeting_allow_mic").into());
                return;
            }
            MicAccess::Denied => {
                self.meeting.error = Some(self.t("meeting_silent").into());
                self.meeting.mic_help = true;
                return;
            }
        }
        let mic = self.prefs.meeting.microphone.clone();
        // when the system audio cannot be opened, the meeting is still recorded from the microphone
        let started = Recorder::start_with(Some(&mic), source).or_else(|e| {
            if source != notecraft_meeting::Source::Both {
                return Err(e);
            }
            notecraft_core::log::error(&format!("meeting: system audio unavailable, microphone only: {e}"));
            self.toast = Some((self.t("meeting_system_unavailable").to_string(), Instant::now()));
            Recorder::start_with(Some(&mic), notecraft_meeting::Source::Microphone)
        });
        let source = started.as_ref().map_or(source, |r| r.source());
        let recorder = match started {
            Ok(r) => r,
            Err(e) => {
                self.meeting.error = Some(format!("{}: {e}", self.t("meeting_mic_error")));
                return;
            }
        };
        let device = recorder.device_name().to_string();
        let vocabulary = self.meeting_vocabulary(&target, block);
        let transcriber = Transcriber::start_full(
            &model.path(),
            &self.prefs.meeting.language,
            &vocabulary,
            &self.prefs.meeting.engine,
            self.prefs.meeting.vad,
        );
        // the people expected on the page are the most voices there can be
        let expected_names = self.meeting_participants(&target, block);
        let expected = expected_names.len();
        transcriber.limit_speakers(other_voices(expected, source == notecraft_meeting::Source::Both));
        if self.prefs.meeting.remember_voices {
            transcriber.use_book(notecraft_meeting::book::Book::load(), expected_names.clone());
        }
        let title = format!("{} {}", self.t("meeting_default_title"), now_label());
        let mut key = String::new();
        self.edit_page(&target, |b| {
            if let Some(m) = b.iter_mut().find(|x| x.id == block) {
                if m.text.trim().is_empty() {
                    m.text = title;
                }
                // a stable id ties the block to its trace and audio; old meetings get one on their next recording
                if m.key.is_empty() {
                    m.key = notecraft_core::ids::new_id();
                }
                key.clone_from(&m.key);
            }
        });
        let split = source == notecraft_meeting::Source::Both;
        let p = &self.prefs.meeting;
        let mut trace = SessionTrace {
            version: format!("{} ({})", env!("CARGO_PKG_VERSION"), env!("NOTECRAFT_COMMIT")),
            started: now_label(),
            // what is really recorded: the microphone alone when the system audio could not be opened
            source: source.id().to_string(),
            device: device.clone(),
            language: p.language.clone(),
            engine: p.engine.clone(),
            model: model.id.to_string(),
            vocabulary: notecraft_meeting::transcribe::vocabulary_terms(&vocabulary).len(),
            ..Default::default()
        };
        let (mut wav_mic, mut wav_sys) = (None, None);
        // audio kept earlier still goes after its 30 days when keeping is switched off
        trace::prune_audio(AUDIO_DAYS);
        if p.keep_audio && !key.is_empty() {
            let n = Trace::load(&key).map_or(0, |t| t.sessions.len()) + 1;
            let dir = trace::meeting_dir(&key);
            let open = |name: String| WavWriter::create(&dir.join(&name)).ok().map(|w| (name, w));
            let main_is_system = source == notecraft_meeting::Source::System;
            if source.uses_mic() {
                if let Some((name, w)) = open(format!("{n}-mic.wav")) {
                    trace.audio.push(name);
                    wav_mic = Some(w);
                }
            }
            if split || main_is_system {
                if let Some((name, w)) = open(format!("{n}-system.wav")) {
                    trace.audio.push(name);
                    wav_sys = Some(w);
                }
            }
        }
        self.meeting.session = Some(Session {
            target,
            block,
            recorder: Some(recorder),
            transcriber,
            pending: Vec::new(),
            pending_sys: Vec::new(),
            split,
            remote_only: source == notecraft_meeting::Source::System
                || (source == notecraft_meeting::Source::Microphone && self.prefs.meeting.room_voices),
            me: self.t("speaker_me").to_string(),
            others: self.t("speaker_others").to_string(),
            parts: Vec::new(),
            speaker_map: Vec::new(),
            ready: false,
            finishing: false,
            started: Instant::now(),
            loudest: 0.0,
            sys_warned: false,
            room_mode: false,
            device,
            key,
            trace,
            tracks: VecDeque::new(),
            wav_mic,
            wav_sys,
            window: (0.0, 0, 0.0, 0, 0.0),
            expected: expected_names,
            voices: Vec::new(),
            names: Vec::new(),
            bound: Vec::new(),
            offers: Vec::new(),
            said: Vec::new(),
            prints: Vec::new(),
        });
    }

    fn stop_meeting(&mut self) {
        let Some(s) = self.meeting.session.as_mut() else { return };
        if s.finishing {
            return;
        }
        if let Some(r) = s.recorder.take() {
            let (mic, sys) = if s.split { r.take_all_split() } else { (r.take_all(), Vec::new()) };
            s.keep(&mic, &sys);
            s.pending.extend(mic);
            s.pending_sys.extend(sys);
        }
        s.note("stop");
        if !s.pending.is_empty() {
            let rest = std::mem::take(&mut s.pending);
            s.push_main(rest);
        }
        if !s.pending_sys.is_empty() {
            let rest = std::mem::take(&mut s.pending_sys);
            s.push_system(rest);
        }
        s.transcriber.finish();
        s.finishing = true;
    }

    /// Adds one piece of transcript to the page, creating the "Transcript" toggle on the first one.
    fn append_transcript(&mut self, target: &Target, block: u64, text: &str) {
        let title = self.t("meeting_transcript").to_string();
        let text = text.to_string();
        self.edit_page(target, |b| {
            let Some(i) = b.iter().position(|x| x.id == block) else { return };
            let depth = b[i].depth;
            let j = match locate(b, i).transcript {
                Some(j) => j,
                None => {
                    let at = i + 1;
                    b.insert(at, Block::new(BlockKind::Toggle { open: true }, title).with_depth(depth));
                    at
                }
            };
            let end = blocks::subtree_end(b, j);
            // each track delivers on its own: the line goes back to its place in the order of the recording
            let said: Vec<&str> = b[j + 1..end].iter().map(|x| x.text.as_str()).collect();
            let at = j + 1 + notecraft_meeting::lines::place_of(&said, &text);
            b.insert(at, Block::paragraph(text).with_depth(depth + 1));
        });
    }

    /// The engine of the other kind, to write the notes again: a model on this Mac ("local"), or a cloud
    /// engine ("cloud": the one of the settings, else the first with a key). Err is the message key.
    fn engine_for(&self, mode: &str) -> Result<Engine, &'static str> {
        let ai = &self.prefs.ai;
        if mode == "local" {
            return Ok(Engine::Ollama { url: ai.ollama_url.clone(), model: ai.ollama_model.clone() });
        }
        if ai.network_lockdown {
            return Err("meeting_notes_lockdown");
        }
        if ai.engine != crate::ai_panel::EngineChoice::Ollama {
            return Ok(ai.engine());
        }
        let mut probe = ai.clone();
        for choice in [
            crate::ai_panel::EngineChoice::Claude,
            crate::ai_panel::EngineChoice::OpenAi,
            crate::ai_panel::EngineChoice::Grok,
        ] {
            probe.engine = choice;
            let e = probe.engine();
            let has_key = match &e {
                Engine::Claude { api_key, .. } | Engine::OpenAi { api_key, .. } | Engine::Grok { api_key, .. } => {
                    !api_key.trim().is_empty()
                }
                _ => false,
            };
            if has_key {
                return Ok(e);
            }
        }
        Err("meeting_notes_no_cloud")
    }

    fn start_notes(&mut self, target: Target, block: u64, transcript: String, chosen: Option<Engine>) {
        let prefs = self.prefs.meeting.clone();
        let transcript = notecraft_meeting::lines::meeting_only(&transcript);
        let page_notes = self
            .ws
            .as_mut()
            .and_then(|ws| {
                NcApp::blocks_mut(ws, &target).map(|b| {
                    // what is written above the meeting: agenda, attendees
                    b.iter()
                        .take_while(|x| x.id != block)
                        .map(|x| x.text.trim())
                        .filter(|t| !t.is_empty())
                        .collect::<Vec<_>>()
                        .join("\n")
                })
            })
            .unwrap_or_default();
        let (title, date) = {
            let t = self
                .ws
                .as_mut()
                .and_then(|ws| {
                    NcApp::blocks_mut(ws, &target)
                        .and_then(|b| b.iter().find(|x| x.id == block).map(|m| m.text.clone()))
                })
                .unwrap_or_default();
            // The date of the meeting, not of the moment the notes are generated.
            let d = notecraft_ai::meeting_date_from_title(&t).unwrap_or_else(|| notecraft_ai::DATE_UNKNOWN.to_string());
            (t, d)
        };
        let effective = self.effective_template();
        let (tpl, custom) = if effective.starts_with("page:") {
            match self.ws.as_ref().and_then(|ws| crate::app::note_template_text(ws, &effective)) {
                Some(t) => (
                    "custom".to_string(),
                    format!(
                        "Follow this template exactly: its headings, their order and its instructions. Fill each part from the transcript; if nothing was said for a part, keep its heading and say so in one short line:\n\n{t}"
                    ),
                ),
                None => ("summary".to_string(), String::new()),
            }
        } else {
            (prefs.template.clone(), prefs.custom.clone())
        };
        let structure = notecraft_ai::notes_structure(&tpl, &custom).to_string();
        let vocabulary = self.meeting_vocabulary(&target, block);
        // the "Voix : ..." line of the notes being replaced, as the person may have corrected it
        let voices = self
            .ws
            .as_mut()
            .and_then(|ws| {
                NcApp::blocks_mut(ws, &target).and_then(|b| {
                    let i = b.iter().position(|x| x.id == block)?;
                    let range = locate(b, i).notes;
                    b[range].iter().map(|x| x.text.trim().to_string()).find(|t| t.starts_with("Voix :"))
                })
            })
            .unwrap_or_default();
        let mut engine = chosen.unwrap_or_else(|| self.prefs.ai.engine());
        // the lockdown comes first: a cloud engine is refused with a clear message, nothing is sent
        if !matches!(engine, Engine::Ollama { .. }) && self.prefs.ai.network_lockdown {
            self.meeting.error = Some(self.t("meeting_notes_lockdown").into());
            return;
        }
        if let Engine::Ollama { model, .. } = &mut engine {
            if model.trim().is_empty() {
                match notecraft_ai::pick_chat_model(&self.ai.models) {
                    Some(m) => *model = m,
                    None => {
                        self.meeting.error = Some(self.t("meeting_no_ai_model").into());
                        return;
                    }
                }
            }
        }
        let engine_label = engine.label();
        let mode = if matches!(engine, Engine::Ollama { .. }) { "local" } else { "cloud" };
        let key = self
            .ws
            .as_mut()
            .and_then(|ws| {
                NcApp::blocks_mut(ws, &target).and_then(|b| b.iter().find(|x| x.id == block).map(|m| m.key.clone()))
            })
            .unwrap_or_default();
        let (tx, rx) = channel();
        let progress = Arc::new(notecraft_ai::pipeline::Progress::default());
        let shared = progress.clone();
        std::thread::spawn(move || {
            // each call may take a few minutes on a small local model; a long meeting makes several calls
            let t = Timeouts { connect: Duration::from_secs(6), total: Duration::from_secs(300) };
            // the same steps and checks whatever the engine; a meeting is read in one go when it fits in what the
            // model can read, part by part otherwise
            let single_pass = if matches!(engine, Engine::Ollama { .. }) {
                notecraft_ai::pipeline::LOCAL_SINGLE_PASS_CHARS
            } else {
                notecraft_ai::pipeline::CLOUD_SINGLE_PASS_CHARS
            };
            let llm = |p: &notecraft_ai::Prompt| notecraft_ai::complete_with_retry(&engine, p, t);
            let req = notecraft_ai::pipeline::NotesRequest {
                structure: &structure,
                title: &title,
                date: &date,
                transcript: &transcript,
                page_notes: &page_notes,
                vocabulary: &vocabulary,
                voices: &voices,
                detailed: false,
            };
            let result = notecraft_ai::pipeline::write_notes_with(&llm, &req, &shared, single_pass).map(|o| {
                // what may be missing from the notes goes to the log, so a cut is never silent
                for w in &o.warnings {
                    notecraft_core::log::warn(&format!("meeting notes: {w}"));
                }
                // who each voice was taken for comes first, as a line the person can correct
                let md = if o.voices.is_empty() { o.markdown } else { format!("{}\n\n{}", o.voices, o.markdown) };
                (md, o.parts, o.flagged)
            });
            let _ = tx.send(result);
        });
        self.meeting.notes = Some(NotesJob {
            target,
            block,
            engine_label,
            key,
            mode,
            started: (now_label(), Instant::now()),
            progress,
            rx,
        });
    }

    /// Put the notes after the meeting block, replacing the previous notes.
    fn insert_notes(&mut self, target: &Target, block: u64, markdown: &str) {
        let new = blocks::from_markdown(markdown);
        if new.is_empty() {
            return;
        }
        self.edit_page(target, |b| {
            let Some(i) = b.iter().position(|x| x.id == block) else { return };
            let depth = b[i].depth;
            let range = locate(b, i).notes;
            // the notes are replaced, nothing else: never the meeting block or its transcript
            if b[range.clone()].iter().any(|x| x.kind == BlockKind::Meeting || is_transcript_block(x)) {
                return;
            }
            b.drain(range.clone());
            for (k, nb) in new.into_iter().enumerate() {
                let d = depth + nb.depth;
                b.insert(i + 1 + k, Block { depth: d, ..nb });
            }
        });
    }

    /// Writes the transcript lines again in the order given (one paragraph per line).
    fn rewrite_transcript(&mut self, target: &Target, block: u64, lines: &[String]) {
        let lines = lines.to_vec();
        self.edit_page(target, |b| {
            let Some(i) = b.iter().position(|x| x.id == block) else { return };
            let Some(j) = locate(b, i).transcript else { return };
            let depth = b[j].depth;
            let end = blocks::subtree_end(b, j);
            let fresh: Vec<Block> = lines.iter().map(|t| Block::paragraph(t.clone()).with_depth(depth + 1)).collect();
            b.splice(j + 1..end, fresh);
        });
    }

    fn close_transcript(&mut self, target: &Target, block: u64) {
        self.edit_page(target, |b| {
            if let Some(i) = b.iter().position(|x| x.id == block) {
                if let Some(j) = locate(b, i).transcript {
                    b[j].kind = BlockKind::Toggle { open: false };
                }
            }
        });
    }

    /// Called every frame: moves audio to the transcriber, text to the page, and collects finished jobs.
    pub fn poll_meeting(&mut self, ctx: &egui::Context) {
        if let Some((block, rx)) = &self.meeting.capture {
            match rx.try_recv() {
                Ok(names) => {
                    let block = *block;
                    self.meeting.capture = None;
                    self.meeting_action(MeetingAction::Captured(block, names));
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => ctx.request_repaint_after(Duration::from_millis(100)),
                Err(_) => self.meeting.capture = None,
            }
        }
        if !self.meeting_busy() {
            return;
        }
        ctx.request_repaint_after(Duration::from_millis(100));
        self.poll_download();
        self.poll_pending_start();
        self.poll_session();
        self.poll_notes();
    }

    /// Starts the recording that was asked for as soon as what it waited for is there.
    fn poll_pending_start(&mut self) {
        let Some((block, since)) = self.meeting.start_after else { return };
        if self.meeting.download.is_some() || self.meeting.session.is_some() {
            return;
        }
        let uses_mic = notecraft_meeting::Source::from_id(&self.prefs.meeting.source).uses_mic();
        let access = if uses_mic { permission::status() } else { MicAccess::Authorized };
        match access {
            MicAccess::Authorized => {
                self.meeting.start_after = None;
                self.meeting.error = None;
                self.start_meeting(block);
            }
            MicAccess::Denied => {
                self.meeting.start_after = None;
                self.meeting.error = Some(self.t("meeting_silent").into());
                self.meeting.mic_help = true;
            }
            MicAccess::NotDetermined if since.elapsed() > Duration::from_secs(120) => self.meeting.start_after = None,
            MicAccess::NotDetermined => {}
        }
    }

    fn poll_download(&mut self) {
        let Some(d) = &self.meeting.download else { return };
        let Ok(r) = d.rx.try_recv() else { return };
        let label = d.label.clone();
        self.meeting.download = None;
        match r {
            Ok(()) => self.notify(format!("{label}: {}", self.t("meeting_model_ready"))),
            Err(e) if e == "cancelled" => self.meeting.start_after = None,
            Err(e) => {
                self.meeting.start_after = None;
                self.meeting.error = Some(format!("{}: {e}", self.t("meeting_download_failed")));
            }
        }
    }

    fn poll_session(&mut self) {
        let mut texts: Vec<String> = Vec::new();
        let mut done = false;
        let mut failed: Option<String> = None;
        let mut silent_system = false;
        let mut device = String::new();
        let (target, block) = {
            let Some(s) = self.meeting.session.as_mut() else { return };
            device.clone_from(&s.device);
            if let Some(r) = &s.recorder {
                let (mic, sys) = if s.split { r.take_split() } else { (r.take(), Vec::new()) };
                s.pending.extend_from_slice(&mic);
                s.pending_sys.extend_from_slice(&sys);
                s.keep(&mic, &sys);
                let r = s.recorder.as_ref().expect("checked above");
                s.loudest = s.loudest.max(r.level());
                // the person recording is heard at once: the microphone is loud and the Mac plays much less
                if s.split {
                    let rms = |v: &[f32]| {
                        if v.is_empty() {
                            0.0
                        } else {
                            (v.iter().map(|x| x * x).sum::<f32>() / v.len() as f32).sqrt()
                        }
                    };
                    let (m, y) = (rms(&mic), rms(&sys));
                    if m > 0.015 && m > 2.0 * y {
                        let me = s.me.clone();
                        s.hear(&me);
                    }
                }
            }
            // The microphone hears people but the Mac plays nothing: the call is heard through the room, so
            // the voices are told apart on the microphone. If the Mac starts playing, the sources are kept apart again.
            // The microphone track is always told apart by voice, so nothing changes in how it is transcribed;
            // this only notes it and tells the person once.
            if s.split && !s.finishing {
                match room_heard(&s.trace.levels) {
                    Some(true) if !s.room_mode => {
                        s.room_mode = true;
                        s.note("room: the Mac plays nothing, voices told apart on the microphone");
                        if !s.sys_warned {
                            s.sys_warned = true;
                            silent_system = true;
                        }
                    }
                    Some(false) if s.room_mode => {
                        s.room_mode = false;
                        s.note("call: the Mac plays sound again");
                    }
                    _ => {}
                }
            }
            if !s.finishing {
                for chunk in due_chunks(&mut s.pending) {
                    s.push_main(chunk);
                }
                if s.split {
                    for chunk in due_chunks(&mut s.pending_sys) {
                        s.push_system(chunk);
                    }
                }
            }
            while let Ok(ev) = s.transcriber.events.try_recv() {
                match ev {
                    Event::Ready => s.ready = true,
                    Event::Text(t) => {
                        let t = relabel(&t, &s.names);
                        for label in labels_in(&t) {
                            s.hear(&label);
                        }
                        s.parts.push(t.clone());
                        texts.push(t);
                        s.said = notecraft_meeting::names::suggest(&s.parts, &s.expected);
                    }
                    Event::Suggest(n, name, score) => {
                        let label = format!("{} {n}", s.others);
                        s.note(&format!("voice book: {label} looks like {name} ({score:.2})"));
                        if !s.offers.iter().any(|(l, _)| *l == label) {
                            s.offers.push((label, name));
                        }
                    }
                    Event::Prints(p) => s.prints = p,
                    Event::Chunk(mut c) => {
                        c.track = s.tracks.pop_front().unwrap_or("mixed").to_string();
                        s.trace.chunks.push(c);
                    }
                    Event::Note(n) => s.note(&n),
                    Event::Speakers(m) => s.speaker_map = m,
                    Event::Done => done = true,
                    Event::Failed(e) => failed = Some(e),
                }
            }
            if !s.finishing && s.started.elapsed() > Duration::from_secs(5) && s.loudest == 0.0 {
                if let Some(r) = &s.recorder {
                    let (cb, peak) = r.stats();
                    // Nobody may be speaking yet in a call: system audio alone is only a problem when it is dead.
                    if r.source() != notecraft_meeting::Source::System || cb == 0 {
                        notecraft_core::log::error(&format!(
                            "meeting: silent source {:?} {:?}: {cb} callbacks, peak {peak}, status {:?}",
                            r.source(),
                            s.device,
                            permission::status()
                        ));
                        let dead_system = r.source().uses_system() && r.system_callbacks() == 0;
                        failed = Some(String::from(if dead_system { "silent_system" } else { "silent" }));
                    }
                }
            }
            (s.target.clone(), s.block)
        };
        for t in texts {
            self.append_transcript(&target, block, &t);
        }
        if silent_system {
            self.toast = Some((self.t("meeting_system_quiet").to_string(), Instant::now()));
        }
        if let Some(e) = failed {
            let dead_system = e == "silent_system";
            if dead_system {
                self.meeting.audio_help = true;
            }
            if e == "silent" {
                self.meeting.silent_device = Some(device.clone());
            }
            let msg = if dead_system {
                self.t("meeting_silent_system").to_string()
            } else if e == "silent" {
                format!("{} {device}. {}", self.t("meeting_silent_device"), self.t("meeting_silent_device_hint"))
            } else {
                format!("{}: {e}", self.t("meeting_failed"))
            };
            self.meeting.error = Some(msg);
            if let Some(mut s) = self.meeting.session.take() {
                s.note(&format!("failed: {e}"));
                s.save_trace();
            }
            return;
        }
        if done {
            let Some(mut s) = self.meeting.session.take() else { return };
            s.save_trace();
            if self.prefs.meeting.remember_voices && !s.bound.is_empty() {
                let mut book = notecraft_meeting::book::Book::load();
                for (n, name) in &s.bound {
                    let Some(Some(k)) = s.speaker_map.get(n - 1) else { continue };
                    if let Some((_, v, secs)) = s.prints.iter().find(|p| p.0 == *k) {
                        book.learn(name, v, *secs);
                    }
                }
                let _ = book.save();
                self.meeting.book_cache.set(None);
            }
            if s.parts.is_empty() {
                self.meeting.error = Some(self.t("meeting_nothing_heard").into());
                return;
            }
            // the two tracks were read on their own: put the lines in the order of the recording, keep once what
            // both tracks heard
            let (lines, doubles) =
                notecraft_meeting::lines::tidy(std::mem::take(&mut s.parts), &s.me, &s.others, &s.speaker_map);
            // what the recording captured after the goodbyes (or before the start) stays in the transcript, marked
            let (lines, outside) = notecraft_meeting::lines::mark_outside(lines);
            s.parts = lines;
            if outside > 0 {
                s.note(&format!("{outside} line(s) outside the meeting marked and kept out of the notes"));
            }
            if doubles > 0 {
                s.note(&format!("{doubles} line(s) heard on both tracks kept once"));
            }
            s.save_trace();
            self.rewrite_transcript(&s.target, s.block, &s.parts);
            self.close_transcript(&s.target, s.block);
            if writes_by_itself(&self.prefs.meeting, self.prefs.ai.leaves_this_mac()) {
                self.start_notes(s.target, s.block, s.parts.join("\n\n"), None);
            }
        }
    }

    fn poll_notes(&mut self) {
        let Some(n) = &self.meeting.notes else { return };
        let r = match n.rx.try_recv() {
            Ok(r) => r,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(_) => Err(AiError::BadResponse("the AI request stopped unexpectedly".into())),
        };
        let (target, block) = (n.target.clone(), n.block);
        let mut nt = NotesTrace {
            started: n.started.0.clone(),
            mode: n.mode.to_string(),
            engine: n.engine_label.clone(),
            seconds: n.started.1.elapsed().as_secs(),
            ..Default::default()
        };
        let key = n.key.clone();
        self.meeting.notes = None;
        match r {
            Ok((text, parts, flagged)) => {
                (nt.parts, nt.flagged) = (parts, flagged);
                let text = uncertain_marks(&text, self.t("meeting_uncertain"));
                self.insert_notes(&target, block, &text);
                set_notes_author(&key, &nt.mode, &nt.engine);
            }
            Err(e) => {
                nt.error = e.to_string();
                self.meeting.error = Some(e.to_string());
            }
        }
        if !key.is_empty() {
            let mut t = Trace::load(&key).unwrap_or_default();
            t.notes.push(nt);
            let _ = t.save(&key);
        }
    }
}

impl NcApp {
    /// The Diagnostic window of a meeting: what really happened, to copy and send, or to open its folder;
    /// and a new transcription of the kept audio with other settings, compared with the first one.
    fn start_enroll(&mut self) {
        if self.meeting.session.is_some() || self.meeting.enroll.is_some() {
            self.meeting.error = Some(self.t("meeting_busy").into());
            return;
        }
        let mut e =
            Enroll { recorder: None, heard: Vec::new(), started: Instant::now(), job: None, error: None, done: false };
        match permission::status() {
            MicAccess::Authorized => {
                match Recorder::start_with(Some(&self.prefs.meeting.microphone), notecraft_meeting::Source::Microphone)
                {
                    Ok(r) => e.recorder = Some(r),
                    Err(err) => e.error = Some(format!("{}: {err}", self.t("meeting_mic_error"))),
                }
            }
            MicAccess::NotDetermined => {
                permission::request();
                e.error = Some(self.t("meeting_allow_mic").into());
            }
            MicAccess::Denied => e.error = Some(self.t("meeting_silent").into()),
        }
        self.meeting.enroll = Some(e);
    }

    /// The window where the person reads the sentences; the voice is learnt on another thread at the end.
    pub fn enroll_ui(&mut self, ctx: &egui::Context) {
        let Some(mut e) = self.meeting.enroll.take() else { return };
        let (pal, lang) = (self.pal, self.prefs.lang);
        if let Some(r) = &e.recorder {
            e.heard.extend(r.take());
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        if let Some(rx) = &e.job {
            match rx.try_recv() {
                Ok(Ok(v)) => {
                    e.job = None;
                    match notecraft_meeting::voice::save(&v) {
                        Ok(()) => e.done = true,
                        Err(err) => e.error = Some(err.to_string()),
                    }
                }
                Ok(Err(err)) => {
                    e.job = None;
                    e.error = Some(format!("{} ({err})", self.t("my_voice_enroll_failed")));
                }
                Err(_) => ctx.request_repaint_after(Duration::from_millis(200)),
            }
        }
        let secs = e.started.elapsed().as_secs();
        let (mut close, mut finish, mut again) = (false, false, false);
        egui::Modal::new(egui::Id::unique("voice-enroll")).show(ctx, |ui| {
            ui.set_width(560.0);
            ui.heading(tr(lang, "my_voice_enroll_title"));
            ui.label(egui::RichText::new(tr(lang, "my_voice_enroll_hint")).size(12.5).color(pal.text_secondary));
            ui.add_space(8.0);
            if e.done {
                ui.label(egui::RichText::new(tr(lang, "my_voice_enroll_done")).size(14.0).color(pal.accent));
            } else if let Some(err) = &e.error {
                ui.label(egui::RichText::new(err).size(12.5).color(pal.danger));
            } else if e.job.is_some() {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(tr(lang, "my_voice_enroll_working"));
                });
            } else {
                for s in notecraft_meeting::voice::sentences(lang == crate::i18n::Lang::Fr) {
                    ui.label(egui::RichText::new(*s).size(16.0).color(pal.text));
                    ui.add_space(4.0);
                }
                ui.add_space(6.0);
                let level = e.recorder.as_ref().map_or(0.0, |r| r.level());
                ui.add(
                    egui::ProgressBar::new(notecraft_meeting::audio::meter(level))
                        .desired_width(300.0)
                        .text(format!("{secs} s")),
                );
            }
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if e.done || e.error.is_some() {
                    if ui.button(tr(lang, "close")).clicked() {
                        close = true;
                    }
                    if e.error.is_some() && ui.button(tr(lang, "my_voice_enroll_again")).clicked() {
                        again = true;
                    }
                } else if e.job.is_none() {
                    let ready = secs >= ENROLL_MIN_SECS;
                    if ui
                        .add_enabled(ready, egui::Button::new(tr(lang, "my_voice_enroll_finish")))
                        .on_disabled_hover_text(tr(lang, "my_voice_enroll_keep_reading"))
                        .clicked()
                    {
                        finish = true;
                    }
                    if ui.button(tr(lang, "cancel")).clicked() {
                        close = true;
                    }
                }
            });
        });
        if finish {
            e.recorder = None;
            let heard = std::mem::take(&mut e.heard);
            let (tx, rx) = channel();
            std::thread::spawn(move || {
                let _ = tx.send(notecraft_meeting::voice::enroll(&heard));
            });
            e.job = Some(rx);
        }
        if again {
            self.meeting.enroll = None;
            self.start_enroll();
        } else if !close {
            self.meeting.enroll = Some(e);
        }
    }

    pub fn diagnostic_ui(&mut self, ctx: &egui::Context) {
        let Some(mut d) = self.meeting.diagnostic.take() else { return };
        let (pal, lang) = (self.pal, self.prefs.lang);
        let fr = lang == crate::i18n::Lang::Fr;
        self.poll_replay(&mut d, fr);
        if d.job.is_some() {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
        let mut close = false;
        let mut start = false;
        let mut replace = false;
        let h = (ctx.content_rect().height() * 0.4).clamp(160.0, 360.0);
        let modal = egui::Modal::new(egui::Id::unique("meeting-diagnostic")).show(ctx, |ui| {
            ui.set_width(780.0);
            ui.heading(tr(lang, "meeting_diagnostic"));
            ui.label(egui::RichText::new(tr(lang, "meeting_diagnostic_hint")).size(12.0).color(pal.text_secondary));
            ui.add_space(6.0);
            egui::ScrollArea::both().id_salt("diag-report").max_height(h).auto_shrink([false, true]).show(ui, |ui| {
                ui.label(egui::RichText::new(&d.report).monospace().size(11.5).color(pal.text));
            });
            ui.add_space(8.0);
            ui.separator();
            ui.label(egui::RichText::new(tr(lang, "meeting_replay")).strong());
            if d.recordings.is_empty() {
                ui.label(egui::RichText::new(tr(lang, "meeting_replay_no_audio")).size(12.0).color(pal.text_secondary));
            } else {
                ui.label(egui::RichText::new(tr(lang, "meeting_replay_hint")).size(12.0).color(pal.text_secondary));
                if d.missing > 0 {
                    ui.label(
                        egui::RichText::new(tr(lang, "meeting_replay_partial")).size(12.0).color(pal.text_secondary),
                    );
                }
                ui.add_enabled_ui(d.job.is_none(), |ui| {
                    ui.horizontal(|ui| {
                        let engines: Vec<(&str, &str)> = [
                            ("auto", tr(lang, "meeting_replay_auto")),
                            ("whisper", "Whisper"),
                            ("parakeet", "Parakeet"),
                        ]
                        .into_iter()
                        .filter(|(id, _)| *id != "parakeet" || models::parakeet_installed())
                        .collect();
                        pick(ui, "diag-engine", &mut d.engine, &engines);
                        let langs = [("auto", tr(lang, "meeting_replay_auto")), ("fr", "Français"), ("en", "English")];
                        pick(ui, "diag-lang", &mut d.language, &langs);
                        let installed: Vec<(&str, &str)> =
                            models::offered().filter(|m| m.installed()).map(|m| (m.id, m.label)).collect();
                        pick(ui, "diag-model", &mut d.model, &installed);
                        if ui.button(tr(lang, "meeting_replay_start")).clicked() {
                            start = true;
                        }
                    });
                });
            }
            if let Some(j) = &d.job {
                let done = j.progress.done.load(std::sync::atomic::Ordering::Relaxed);
                let total = j.progress.total.load(std::sync::atomic::Ordering::Relaxed).max(1);
                let part = j.part.load(std::sync::atomic::Ordering::Relaxed);
                ui.horizontal(|ui| {
                    ui.add(egui::ProgressBar::new(done as f32 / total as f32).desired_width(420.0).text(format!(
                        "{} {part}/{} · {}/{} min",
                        tr(lang, "meeting_replay_running"),
                        d.recordings.len(),
                        done / 60,
                        total / 60
                    )));
                    if ui.button(tr(lang, "cancel")).clicked() {
                        j.progress.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                    }
                });
            }
            if let Some(e) = &d.error {
                ui.label(egui::RichText::new(e).size(12.0).color(pal.danger));
            }
            if let Some(r) = &d.result {
                ui.add_space(4.0);
                ui.label(egui::RichText::new(&r.table).monospace().size(11.5).color(pal.text));
                egui::ScrollArea::vertical().id_salt("diag-new").max_height(h * 0.8).auto_shrink([false, true]).show(
                    ui,
                    |ui| {
                        ui.label(egui::RichText::new(r.lines.join("\n")).size(12.0).color(pal.text));
                    },
                );
                ui.horizontal(|ui| {
                    if ui.button(tr(lang, "meeting_replay_copy")).clicked() {
                        ui.ctx().copy_text(r.lines.join("\n"));
                    }
                    if ui
                        .button(tr(lang, "meeting_replay_replace"))
                        .on_hover_text(tr(lang, "meeting_replay_replace_hint"))
                        .clicked()
                    {
                        replace = true;
                    }
                });
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button(tr(lang, "meeting_diagnostic_copy")).clicked() {
                    ui.ctx().copy_text(d.report.clone());
                }
                let dir = trace::meeting_dir(&d.key);
                if dir.exists() && ui.button(tr(lang, "meeting_diagnostic_folder")).clicked() {
                    crate::app::reveal(&dir.join("trace.json"));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button(tr(lang, "close")).clicked() {
                        close = true;
                    }
                });
            });
        });
        if start {
            self.start_replay(&mut d);
        }
        if replace {
            if let Some(r) = d.result.take() {
                self.replace_transcript(&d.target, d.block, &r.lines);
                self.notify(self.t("meeting_replay_replaced").to_string());
            }
        }
        if close || modal.should_close() {
            if let Some(j) = &d.job {
                j.progress.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
            }
        } else {
            self.meeting.diagnostic = Some(d);
        }
    }

    /// Transcribes every kept recording of the meeting again, one after the other, on a background thread.
    fn start_replay(&mut self, d: &mut Diagnostic) {
        if self.meeting.session.is_some() {
            d.error = Some(self.t("meeting_busy").into());
            return;
        }
        let Some(model) = WhisperModel::by_id(&d.model).filter(|m| m.installed()) else { return };
        let vocabulary = self.meeting_vocabulary(&d.target, d.block);
        let opts = replay::Options {
            model: model.path(),
            model_id: model.id.to_string(),
            language: d.language.clone(),
            vocabulary,
            engine: d.engine.clone(),
            me: self.t("speaker_me").to_string(),
            others: self.t("speaker_others").to_string(),
            vad: self.prefs.meeting.vad,
            speakers: other_voices(
                self.meeting_participants(&d.target, d.block).len(),
                self.prefs.meeting.source == "both",
            ),
        };
        let (dir, recordings) = (trace::meeting_dir(&d.key), d.recordings.clone());
        let progress = Arc::new(replay::Progress::default());
        let part = Arc::new(std::sync::atomic::AtomicUsize::new(1));
        let (p2, part2) = (progress.clone(), part.clone());
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            // one recording that fails does not cancel the others
            let (mut out, mut failed) = (Vec::new(), Vec::new());
            for (k, (audio, room)) in recordings.into_iter().enumerate() {
                part2.store(k + 1, std::sync::atomic::Ordering::Relaxed);
                match replay::run(&dir, &audio, room, &opts, &p2) {
                    Ok(o) => out.push(o),
                    Err(e) if e == "cancelled" => {
                        let _ = tx.send(Err(e));
                        return;
                    }
                    Err(e) => failed.push(format!("{}: {e}", k + 1)),
                }
            }
            let _ = tx.send(if out.is_empty() { Err(failed.join(" · ")) } else { Ok((out, failed)) });
        });
        d.error = None;
        d.result = None;
        d.job = Some(ReplayJob { progress, part, rx });
    }

    /// Collects a finished new transcription: saves it next to the meeting and compares it with the first.
    fn poll_replay(&mut self, d: &mut Diagnostic, fr: bool) {
        let Some(j) = &d.job else { return };
        let r = match j.rx.try_recv() {
            Ok(r) => r,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(_) => Err("the new transcription stopped unexpectedly".into()),
        };
        d.job = None;
        let (outcomes, failed) = match r {
            Ok(o) => o,
            Err(e) if e == "cancelled" => return,
            Err(e) => {
                d.error = Some(format!("{}: {e}", self.t("meeting_failed")));
                return;
            }
        };
        let mut t = Trace::load(&d.key).unwrap_or_default();
        let before_chunks: Vec<ChunkTrace> = t.sessions.iter().flat_map(|s| s.chunks.clone()).collect();
        let mut lines = Vec::new();
        let mut after_chunks = Vec::new();
        for mut o in outcomes {
            o.trace.started = now_label();
            lines.append(&mut o.lines);
            after_chunks.extend(o.trace.chunks.iter().cloned());
            t.replays.push(o.trace);
        }
        let n = t.replays.len();
        let _ = t.save(&d.key);
        let _ = std::fs::write(trace::meeting_dir(&d.key).join(format!("replay-{n}.txt")), lines.join("\n"));
        let vocabulary = self.prefs.meeting.vocabulary.clone();
        let before_lines = self.transcript_lines(&d.target, d.block);
        let before = trace::metrics(&before_lines, &before_chunks, &vocabulary);
        let after = trace::metrics(&lines, &after_chunks, &vocabulary);
        d.report = trace::report(&t, fr);
        d.result = Some(ReplayResult { table: trace::compare(&before, &after, fr), lines });
        if !failed.is_empty() {
            d.error = Some(format!("{} ({})", self.t("meeting_replay_partial"), failed.join(" · ")));
        }
    }

    /// The words given to the speech engine: the person's vocabulary, then the names found in the page above
    /// the meeting (its title, agenda, attendees).
    /// The attendees written on the page above the meeting ("Participants: Julie, Luc, Marc").
    fn meeting_participants(&mut self, target: &Target, block: u64) -> Vec<String> {
        let page = self
            .ws
            .as_mut()
            .and_then(|ws| {
                NcApp::blocks_mut(ws, target).map(|b| {
                    b.iter().take_while(|x| x.id != block).map(|x| x.text.as_str()).collect::<Vec<_>>().join("\n")
                })
            })
            .unwrap_or_default();
        notecraft_ai::pipeline::participants_in(&page)
    }

    fn meeting_vocabulary(&mut self, target: &Target, block: u64) -> String {
        let page = self
            .ws
            .as_mut()
            .and_then(|ws| {
                NcApp::blocks_mut(ws, target).map(|b| {
                    b.iter().take_while(|x| x.id != block).map(|x| x.text.as_str()).collect::<Vec<_>>().join("\n")
                })
            })
            .unwrap_or_default();
        let title = match (self.ws.as_ref(), target) {
            (Some(ws), Target::Doc(notecraft_core::DocId::Page(id))) => {
                ws.pages.get(id).map(|p| p.meta.title.clone()).unwrap_or_default()
            }
            _ => String::new(),
        };
        // the title does not use up the places of the page's names
        let mut names = notecraft_meeting::transcribe::names_in(&page, 30);
        for n in notecraft_meeting::transcribe::names_in(&title, 10) {
            if !names.iter().any(|x| x.eq_ignore_ascii_case(&n)) {
                names.push(n);
            }
        }
        let mut v = self.prefs.meeting.vocabulary.trim().to_string();
        // a page called "Glossary" or "Glossaire" holds more terms, one per line ("Elio, Helio → Surelio")
        if let Some(ws) = self.ws.as_ref() {
            let glossary = ws
                .pages
                .values()
                .find(|p| matches!(p.meta.title.trim().to_lowercase().as_str(), "glossary" | "glossaire"));
            for b in glossary.map(|p| p.blocks.as_slice()).unwrap_or_default() {
                let t = b.text.trim();
                if !t.is_empty() && t.chars().count() <= 120 {
                    if !v.is_empty() {
                        v.push('\n');
                    }
                    v.push_str(t);
                }
            }
        }
        for n in names {
            if !v.is_empty() {
                v.push('\n');
            }
            v.push_str(&n);
        }
        v
    }

    /// The lines of the meeting's transcript, as written in the page.
    fn transcript_lines(&mut self, target: &Target, block: u64) -> Vec<String> {
        let Some(b) = self.ws.as_mut().and_then(|ws| NcApp::blocks_mut(ws, target)) else { return Vec::new() };
        let Some(i) = b.iter().position(|x| x.id == block) else { return Vec::new() };
        let Some(j) = locate(b, i).transcript else { return Vec::new() };
        let end = blocks::subtree_end(b, j);
        b[j + 1..end].iter().map(|x| x.text.clone()).filter(|t| !t.trim().is_empty()).collect()
    }

    /// Puts the new transcription in place of the transcript (the page history keeps the old one).
    fn replace_transcript(&mut self, target: &Target, block: u64, lines: &[String]) {
        let title = self.t("meeting_transcript").to_string();
        let lines = lines.to_vec();
        self.edit_page(target, |b| {
            let Some(i) = b.iter().position(|x| x.id == block) else { return };
            let depth = b[i].depth;
            let j = match locate(b, i).transcript {
                Some(j) => j,
                None => {
                    b.insert(i + 1, Block::new(BlockKind::Toggle { open: false }, title).with_depth(depth));
                    i + 1
                }
            };
            let end = blocks::subtree_end(b, j);
            b.drain(j + 1..end);
            for (k, l) in lines.into_iter().enumerate() {
                b.insert(j + 1 + k, Block::paragraph(l).with_depth(depth + 1));
            }
        });
    }
}

/// A small drop-down that picks one of `options` (id, label) into `value`.
fn pick(ui: &mut egui::Ui, id: &str, value: &mut String, options: &[(&str, &str)]) {
    let shown = options.iter().find(|o| o.0 == value.as_str()).map_or(value.as_str(), |o| o.1).to_string();
    egui::ComboBox::from_id_salt(id).selected_text(shown).show_ui(ui, |ui| {
        for (k, label) in options {
            if ui.selectable_label(value.as_str() == *k, *label).clicked() {
                *value = k.to_string();
            }
        }
    });
}

/// Writes the "(?)" the checks put on doubtful lines as the word of the person's language ("(incertain)").
pub fn uncertain_marks(notes: &str, word: &str) -> String {
    let mark = format!("({word})");
    if mark == "(?)" {
        return notes.to_string();
    }
    let mut out: Vec<String> = notes
        .lines()
        .map(|l| match l.trim_end().strip_suffix("(?)") {
            Some(rest) => format!("{rest}{mark}"),
            None => l.to_string(),
        })
        .collect();
    if notes.ends_with('\n') {
        out.push(String::new());
    }
    out.join("\n")
}

/// Meeting id -> who wrote its notes (mode, engine), or None when no notes were written.
type Authors = std::collections::HashMap<String, Option<(String, String)>>;
/// Block -> (size of the transcript, suggested (speaker, name) pairs).
type Suggestions = std::collections::HashMap<u64, (usize, Vec<(String, String)>)>;

thread_local! {
    /// Who wrote the notes of each meeting (meeting id -> mode and engine), read once from the trace.
    static AUTHORS: std::cell::RefCell<Authors> =
        std::cell::RefCell::new(Default::default());
    /// Name suggestions per meeting block, kept while its transcript does not change: (block, lines) -> pairs.
    static SUGGESTIONS: std::cell::RefCell<Suggestions> =
        std::cell::RefCell::new(Default::default());
}

/// Who wrote the last notes of a meeting: ("local" or "cloud", engine and model).
pub fn notes_author(key: &str) -> Option<(String, String)> {
    if key.is_empty() {
        return None;
    }
    AUTHORS.with(|a| {
        a.borrow_mut()
            .entry(key.to_string())
            .or_insert_with(|| {
                Trace::load(key).and_then(|t| {
                    t.notes.iter().rev().find(|n| n.error.is_empty()).map(|n| (n.mode.clone(), n.engine.clone()))
                })
            })
            .clone()
    })
}

fn set_notes_author(key: &str, mode: &str, engine: &str) {
    if !key.is_empty() {
        AUTHORS.with(|a| a.borrow_mut().insert(key.to_string(), Some((mode.to_string(), engine.to_string()))));
    }
}

/// Real names suggested for the numbered speakers of a meeting's transcript (block `j` is the transcript
/// toggle); `known` are names written on the page.
pub fn name_suggestions(blocks: &[Block], block: u64, j: usize) -> Vec<(String, String)> {
    let end = blocks::subtree_end(blocks, j);
    let lines: Vec<String> = blocks[j + 1..end].iter().map(|b| b.text.clone()).collect();
    let n = lines.len() + lines.iter().map(String::len).sum::<usize>();
    SUGGESTIONS.with(|c| {
        let mut c = c.borrow_mut();
        if let Some((m, v)) = c.get(&block) {
            if *m == n {
                return v.clone();
            }
        }
        let i = blocks.iter().position(|b| b.id == block).unwrap_or(0);
        let page: String = blocks[..i].iter().map(|b| b.text.as_str()).collect::<Vec<_>>().join("\n");
        let known = notecraft_meeting::transcribe::names_in(&page, 30);
        let v = notecraft_meeting::names::suggest(&lines, &known);
        c.insert(block, (n, v.clone()));
        v
    })
}

/// Label of a note template in the current language.
pub fn template_label(lang: crate::i18n::Lang, key: &str) -> &'static str {
    tr(lang, &format!("tpl_{key}"))
}

/// Short clock text for the card.
pub fn clock(d: Duration) -> String {
    mmss(d)
}

/// Cuts off every piece of `pending` that is ready to be transcribed (in a pause, or at the longest length).
fn due_chunks(pending: &mut Vec<f32>) -> Vec<Vec<f32>> {
    let mut out = Vec::new();
    while let Some(n) = chunker::next_cut(pending) {
        out.push(pending.drain(..n).collect());
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_person_recording_is_not_counted_among_the_other_voices() {
        assert_eq!(other_voices(7, true), 6);
        assert_eq!(other_voices(7, false), 7);
        assert_eq!((other_voices(0, true), other_voices(1, true)), (0, 1));
    }

    #[test]
    fn a_voice_named_while_recording_is_called_by_its_name_in_the_next_lines_only() {
        let names = vec![("Speaker 2".to_string(), "Paul".to_string())];
        let text = "[00:10] Speaker 2 : Hello everyone\n\n[00:14] Me : Hi Paul\n\n[00:20] Speaker 3 : Hello";
        let out = relabel(text, &names);
        assert_eq!(labels_in(&out), vec!["Paul", "Me", "Speaker 3"]);
        assert!(out.contains("[00:10] Paul : Hello everyone"));
        // a line that only mentions the label is left alone
        assert_eq!(relabel("[00:30] Me : Speaker 2 : is back", &names), "[00:30] Me : Speaker 2 : is back");
        assert_eq!(relabel("Speaker 2 : no time tag", &names), "Paul : no time tag");
    }

    #[test]
    fn older_settings_files_get_the_voice_book_switched_on() {
        let p: MeetingPrefs = serde_json::from_str(r#"{"language":"fr","source":"mic"}"#).unwrap();
        assert!(p.remember_voices);
        assert_eq!(p.language, "fr");
    }

    #[test]
    fn notes_are_never_sent_to_a_cloud_engine_without_a_click() {
        let mut p = MeetingPrefs::default();
        assert!(writes_by_itself(&p, false));
        assert!(!writes_by_itself(&p, true));
        p.auto_notes = false;
        assert!(!writes_by_itself(&p, false));
        p.auto_notes = true;
        p.notes_ai = false;
        assert!(!writes_by_itself(&p, false));
    }

    #[test]
    fn what_is_no_longer_a_setting_goes_back_to_its_default() {
        let mut p: MeetingPrefs = serde_json::from_str(
            r#"{"rev":4,"language":"en","situation":"room","source":"mic","room_voices":true,"vad":false,"notes_ai":false,"auto_notes":false,"keep_audio":false,"remember_voices":false,"microphone":"USB","structured_notes":true}"#,
        )
        .unwrap();
        p.upgrade();
        assert_eq!((p.language.as_str(), p.situation.as_str(), p.source.as_str()), ("auto", "auto", "both"));
        assert!(!p.room_voices && p.vad);
        // what was refused stays refused
        assert!(!p.notes_ai && !p.auto_notes && !p.keep_audio);
        // what is still a choice is left alone
        assert!(!p.remember_voices);
        assert_eq!(p.microphone, "USB");
        assert_eq!(p.rev, PREFS_REV);
    }

    #[test]
    fn a_retired_speech_model_is_replaced_once() {
        let mut p = MeetingPrefs { model: "small".into(), rev: 1, ..MeetingPrefs::default() };
        p.upgrade();
        assert!(!matches!(p.model.as_str(), "base" | "small"), "{}", p.model);
        // a later choice of the user is left alone
        let mut q = MeetingPrefs { model: "large-f16".into(), rev: 2, ..MeetingPrefs::default() };
        q.upgrade();
        assert_eq!(q.model, "large-f16");
    }

    use super::*;

    fn b(kind: BlockKind, text: &str, depth: u8) -> Block {
        Block::new(kind, text).with_depth(depth)
    }

    fn transcript(lines: &[&str]) -> Vec<Block> {
        let mut v = vec![b(BlockKind::Meeting, "M", 0), b(BlockKind::Toggle { open: true }, "Transcript", 0)];
        v.extend(lines.iter().map(|l| b(BlockKind::Paragraph, l, 1)));
        v
    }

    #[test]
    fn speakers_are_listed_in_order_and_ordinary_colons_are_not_speakers() {
        let blocks = transcript(&[
            "Speaker 1 : hello everyone",
            "Me : hi",
            "Speaker 2 : ok",
            "Speaker 1 : next point",
            "Attention : the budget changed",
            "no label at all",
        ]);
        assert_eq!(speakers(&blocks, 1), vec!["Speaker 1", "Me", "Speaker 2"]);
        // a transcript of the microphone alone, with French typography, has no speakers
        let blocks = transcript(&["Attention : le budget", "Rappel : la date", "Voici le point : suite"]);
        assert!(speakers(&blocks, 1).is_empty());
    }

    #[test]
    fn a_name_you_typed_stays_a_speaker_once_it_opens_two_paragraphs() {
        let mut blocks = transcript(&["Speaker 1 : a", "Speaker 2 : b", "Speaker 1 : c"]);
        assert_eq!(rename_speaker(&mut blocks, 1, "Speaker 1", "Thomas Martin"), 2);
        assert_eq!(speakers(&blocks, 1), vec!["Thomas Martin", "Speaker 2"]);
        assert_eq!(rename_speaker(&mut blocks, 1, "Thomas Martin", "Thomas"), 2, "it can be renamed again");
    }

    #[test]
    fn renaming_changes_only_that_speaker_and_keeps_the_text_untouched() {
        let mut blocks = transcript(&["Speaker 1 : a : b", "Speaker 2 : Speaker 1 said so", "Speaker 1 : c"]);
        assert_eq!(rename_speaker(&mut blocks, 1, "Speaker 1", "Anna"), 2);
        let texts: Vec<&str> = blocks[2..].iter().map(|x| x.text.as_str()).collect();
        assert_eq!(texts, vec!["Anna : a : b", "Speaker 2 : Speaker 1 said so", "Anna : c"]);
    }

    #[test]
    fn renaming_to_an_existing_name_merges_two_speakers() {
        let mut blocks = transcript(&["Speaker 1 : a", "Speaker 2 : b", "Speaker 3 : c"]);
        assert_eq!(rename_speaker(&mut blocks, 1, "Speaker 3", "Speaker 1"), 1);
        assert_eq!(speakers(&blocks, 1), vec!["Speaker 1", "Speaker 2"]);
    }

    #[test]
    fn doubtful_lines_are_marked_in_the_person_s_language() {
        let notes = "## Décisions\n- Budget de 40 k (?)\n- On livre vendredi\n";
        assert_eq!(
            uncertain_marks(notes, "incertain"),
            "## Décisions\n- Budget de 40 k (incertain)\n- On livre vendredi\n"
        );
        assert_eq!(uncertain_marks(notes, "?"), notes);
    }

    #[test]
    fn the_room_is_told_from_the_last_half_minute_not_from_the_start() {
        let w = |mic: f32, system: f32| Levels { at: 0.0, mic, system };
        assert_eq!(room_heard(&[]), None);
        assert_eq!(room_heard(&[w(0.05, 0.0), w(0.05, 0.0)]), None, "too early");
        assert_eq!(room_heard(&[w(0.05, 0.0), w(0.05, 0.0), w(0.05, 0.0)]), Some(true));
        assert_eq!(room_heard(&[w(0.005, 0.0), w(0.005, 0.0), w(0.005, 0.0)]), None, "nobody speaks");
        assert_eq!(room_heard(&[w(0.05, 0.0), w(0.05, 0.0), w(0.05, 0.01)]), Some(false), "the Mac plays");
        // a call that played at the start and stopped is seen too (the old peak-based check never saw it)
        assert_eq!(room_heard(&[w(0.05, 0.3), w(0.05, 0.0), w(0.05, 0.0), w(0.05, 0.0)]), Some(true));
    }

    #[test]
    fn a_time_in_front_of_a_line_does_not_hide_the_speaker() {
        let mut blocks = transcript(&["[00:05] Speaker 1 : a", "[00:09] Speaker 2 : b", "[01:02] Speaker 1 : c"]);
        assert_eq!(speakers(&blocks, 1), vec!["Speaker 1", "Speaker 2"]);
        assert_eq!(rename_speaker(&mut blocks, 1, "Speaker 1", "Anna"), 2);
        let texts: Vec<&str> = blocks[2..].iter().map(|b| b.text.as_str()).collect();
        assert_eq!(texts, vec!["[00:05] Anna : a", "[00:09] Speaker 2 : b", "[01:02] Anna : c"]);
    }

    #[test]
    fn bad_names_and_other_transcripts_are_left_alone() {
        let mut blocks = transcript(&["Speaker 1 : a"]);
        for bad in ["", "   ", "a : b", "line\nbreak", "one two three four five", &"x".repeat(40), "Speaker 1"] {
            assert_eq!(rename_speaker(&mut blocks, 1, "Speaker 1", bad), 0, "{bad:?}");
        }
        assert_eq!(blocks[2].text, "Speaker 1 : a");
        // another meeting's transcript, after the next meeting block, is out of reach
        let mut two = transcript(&["Speaker 1 : a"]);
        two.push(b(BlockKind::Paragraph, "Speaker 1 : outside", 0));
        assert_eq!(rename_speaker(&mut two, 1, "Speaker 1", "Z"), 1);
        assert_eq!(two[3].text, "Speaker 1 : outside");
    }

    #[test]
    fn finds_the_transcript_and_the_notes() {
        let blocks = vec![
            b(BlockKind::Paragraph, "intro", 0),
            b(BlockKind::Meeting, "Weekly", 0),
            b(BlockKind::Heading(2), "Summary", 0),
            b(BlockKind::Paragraph, "We ship.", 0),
            b(BlockKind::Toggle { open: false }, "Transcript", 0),
            b(BlockKind::Paragraph, "hello there", 1),
            b(BlockKind::Paragraph, "after", 0),
        ];
        let l = locate(&blocks, 1);
        assert_eq!(l.transcript, Some(4));
        assert_eq!(l.notes, 2..4);
        assert_eq!(transcript_text(&blocks, 4), "hello there");
    }

    #[test]
    fn a_meeting_without_transcript_has_no_notes_range() {
        let blocks = vec![b(BlockKind::Meeting, "", 0), b(BlockKind::Paragraph, "x", 0)];
        let l = locate(&blocks, 0);
        assert_eq!(l.transcript, None);
        assert!(l.notes.is_empty());
    }

    #[test]
    fn does_not_borrow_the_transcript_of_the_next_meeting() {
        let blocks = vec![
            b(BlockKind::Meeting, "A", 0),
            b(BlockKind::Meeting, "B", 0),
            b(BlockKind::Toggle { open: false }, "Transcript", 0),
        ];
        assert_eq!(locate(&blocks, 0).transcript, None);
        assert_eq!(locate(&blocks, 1).transcript, Some(2));
    }

    #[test]
    fn transcript_title_in_both_languages() {
        assert!(is_transcript_title("Transcript"));
        assert!(is_transcript_title(" transcription "));
        assert!(!is_transcript_title("Notes"));
    }
}

#[cfg(test)]
mod chunk_tests {
    use super::*;

    #[test]
    fn pieces_are_cut_in_pauses_and_the_rest_waits() {
        let sr = notecraft_meeting::SAMPLE_RATE;
        // 8 s of speech, a 1 s pause, then 3 s more speech
        let mut pending: Vec<f32> = Vec::new();
        pending.extend(std::iter::repeat_n(0.2, 8 * sr));
        pending.extend(std::iter::repeat_n(0.0, sr));
        pending.extend(std::iter::repeat_n(0.2, 3 * sr));
        let total = pending.len();
        let chunks = due_chunks(&mut pending);
        assert_eq!(chunks.len(), 1, "one cut, inside the pause");
        let cut = chunks[0].len();
        assert!(cut > 8 * sr && cut < 9 * sr + sr / 2, "cut in the pause, not in a word: {cut}");
        assert_eq!(cut + pending.len(), total, "nothing lost");
        // too short to cut yet
        assert!(due_chunks(&mut pending).is_empty());
    }

    #[test]
    fn nonstop_speech_is_cut_at_the_longest_length() {
        let sr = notecraft_meeting::SAMPLE_RATE;
        let mut pending = vec![0.2f32; 60 * sr];
        let chunks = due_chunks(&mut pending);
        assert!(chunks.len() >= 2 && chunks.iter().all(|c| c.len() <= chunker::MAX_SECS * sr + sr));
        assert_eq!(chunks.iter().map(Vec::len).sum::<usize>() + pending.len(), 60 * sr);
    }
}
