//! Whisper running on this Mac, fed one chunk of speech at a time from a background thread.

use std::collections::HashMap;
use std::path::Path;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Mutex;

/// What the worker reports back.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// The model is loaded and ready.
    Ready,
    /// Text for one chunk, in order.
    Text(String),
    /// What happened to one chunk: sent once for every chunk pushed, in order, before its text. The track is
    /// left empty: the caller knows which track it pushed.
    Chunk(crate::trace::ChunkTrace),
    /// A voice of this meeting sounds like a person of the voice book: (voice number from 1, name, closeness).
    Suggest(usize, String, f32),
    /// Sent with `Speakers`: the voice of each final number (from 0), with the seconds heard.
    Prints(Vec<(usize, Vec<f32>, f32)>),
    /// Sent just before `Done`: who each voice number given during the meeting is in the end (`None`: the person
    /// recording), after the voices were put together over the whole meeting.
    Speakers(Vec<Option<usize>>),
    /// Something worth keeping in the meeting's trace ("echo removed at 12:31", "voice learnt").
    Note(String),
    /// Every chunk sent before `finish` has been transcribed.
    Done,
    Failed(String),
}

/// Who a chunk of audio belongs to.
#[derive(Debug, Clone, PartialEq)]
enum Speaker {
    /// Not said: the text is kept as it is.
    Unknown,
    /// One known person ("Me").
    Named(String),
    /// The people on the other end: told apart by their voices and numbered, "Speaker 1", "Speaker 2"...
    Remote(String),
    /// The microphone when the other people have their own track: the person recording (first name) or
    /// someone else in the room (numbered with the other voices). What the microphone only picks up from the
    /// speakers (the call itself) is removed.
    Mic(String, String),
}

enum Job {
    /// Samples, who they belong to, and where they start in the recording (seconds).
    Chunk(Vec<f32>, Speaker, f32),
    /// Report `Done` once the queue is empty; true to keep what was learnt about the voice of the person recording.
    Finish(bool),
    /// How many people are expected at most (0 = unknown): the voices are joined down to it when the meeting ends.
    Limit(usize),
    /// The voice book to look in, and the names of the people expected (empty = anyone of the book).
    Book(crate::book::Book, Vec<String>),
}

/// Handle to the worker thread. Drop it to stop the worker.
pub struct Transcriber {
    tx: Sender<Job>,
    /// Samples pushed so far for each source, to know where in the recording a chunk starts.
    clock: Mutex<HashMap<String, usize>>,
    pub events: Receiver<Event>,
}

impl Transcriber {
    /// Loads the model at `model` on a background thread. `language` is "auto" or a code such as "fr".
    pub fn start(model: &Path, language: &str) -> Transcriber {
        Transcriber::start_with(model, language, "")
    }

    /// Like `start`, with the person's own words (names, projects, jargon) given to the model as a hint,
    /// separated by commas or lines. See `vocabulary_prompt`.
    pub fn start_with(model: &Path, language: &str, vocabulary: &str) -> Transcriber {
        Transcriber::start_engine(model, language, vocabulary, "whisper")
    }

    /// Like `start_with`, and `engine` says which speech engine to use: "whisper", "parakeet" (when its files
    /// are installed) or "auto" (see `choose_engine`).
    pub fn start_engine(model: &Path, language: &str, vocabulary: &str, engine: &str) -> Transcriber {
        Transcriber::start_full(model, language, vocabulary, engine, crate::models::vad_installed())
    }

    /// Like `start_engine`; `vad` lets Whisper skip the parts without speech with the Silero model, when it
    /// is downloaded (fewer invented lines on silence and noise).
    pub fn start_full(model: &Path, language: &str, vocabulary: &str, engine: &str, vad: bool) -> Transcriber {
        let (tx, rx) = channel::<Job>();
        let vad = vad.then(crate::models::vad_path).filter(|p| p.is_file());
        let (etx, events) = channel::<Event>();
        let model = model.to_path_buf();
        let language = language.to_string();
        let vocabulary = vocabulary.to_string();
        let engine = engine.to_string();
        std::thread::spawn(move || worker(&model, &language, &vocabulary, &engine, vad.as_deref(), &rx, &etx));
        Transcriber { tx, clock: Mutex::new(HashMap::new()), events }
    }

    /// Where a chunk of `len` samples from the source `key` starts in the recording, in seconds.
    fn stamp(&self, key: &str, len: usize) -> f32 {
        let mut clock = self.clock.lock().unwrap_or_else(|e| e.into_inner());
        let n = clock.entry(key.to_string()).or_insert(0);
        let start = *n as f32 / crate::SAMPLE_RATE as f32;
        *n += len;
        start
    }

    pub fn push(&self, samples: Vec<f32>) {
        let at = self.stamp("", samples.len());
        let _ = self.tx.send(Job::Chunk(samples, Speaker::Unknown, at));
    }

    /// Like `push`, but the text comes back as "label : text" (who is speaking, when the sources are kept apart).
    pub fn push_labeled(&self, samples: Vec<f32>, label: &str) {
        let at = self.stamp(&format!("n:{label}"), samples.len());
        let _ = self.tx.send(Job::Chunk(samples, Speaker::Named(label.to_string()), at));
    }

    /// Like `push` for audio of other people: each stretch of speech is given a number by its voice and
    /// comes back as "prefix 2 : text". The numbers are kept for the whole meeting.
    pub fn push_remote(&self, samples: Vec<f32>, prefix: &str) {
        let at = self.stamp(&format!("r:{prefix}"), samples.len());
        let _ = self.tx.send(Job::Chunk(samples, Speaker::Remote(prefix.to_string()), at));
    }

    /// The microphone track when the other people have their own track (`push_remote`): the text comes back
    /// as "me : text" for the person recording, "others N : text" for someone else in the room, and the call
    /// heard again through the speakers is left out.
    pub fn push_mic(&self, samples: Vec<f32>, me: &str, others: &str) {
        let at = self.stamp("m:", samples.len());
        let _ = self.tx.send(Job::Chunk(samples, Speaker::Mic(me.to_string(), others.to_string()), at));
    }

    /// Asks for `Event::Done` once the queue is empty. What the meeting taught about the voice of the person
    /// recording is kept for the next meetings.
    pub fn finish(&self) {
        let _ = self.tx.send(Job::Finish(true));
    }

    /// How many people are expected at most; the voices are joined down to that number when the meeting ends.
    pub fn use_book(&self, book: crate::book::Book, among: Vec<String>) {
        let _ = self.tx.send(Job::Book(book, among));
    }

    pub fn limit_speakers(&self, n: usize) {
        let _ = self.tx.send(Job::Limit(n));
    }

    /// Like `finish`, without learning the voice (a meeting transcribed again must not count twice).
    pub fn finish_without_learning(&self) {
        let _ = self.tx.send(Job::Finish(false));
    }
}

/// "[12:31]" ("[1:12:31]" after the first hour): when in the recording a line starts.
pub fn time_tag(secs: f32) -> String {
    let t = secs.max(0.0) as u64;
    let (h, m, s) = (t / 3600, t / 60 % 60, t % 60);
    if h > 0 {
        format!("[{h}:{m:02}:{s:02}]")
    } else {
        format!("[{m:02}:{s:02}]")
    }
}

/// A transcript line into (its time tag, the rest): "[12:31] Me : hi" gives (Some("[12:31]"), "Me : hi").
/// A line without a tag (an older transcript) comes back whole.
pub fn split_time(line: &str) -> (Option<&str>, &str) {
    let t = line.trim_start();
    if let Some(end) = t.find(']') {
        let tag = &t[..=end];
        let inner = &tag[1..tag.len() - 1];
        let parts: Vec<&str> = inner.split(':').collect();
        let digits = |p: &&str| !p.is_empty() && p.len() <= 2 && p.chars().all(|c| c.is_ascii_digit());
        if t.starts_with('[') && (parts.len() == 2 || parts.len() == 3) && parts.iter().all(digits) {
            return (Some(tag), t[end + 1..].trim_start());
        }
    }
    (None, line)
}

/// "Me : text" when the speaker is known, the text alone otherwise.
pub fn labeled(label: Option<&str>, text: String) -> String {
    match label {
        Some(l) if !l.is_empty() => format!("{l} : {text}"),
        _ => text,
    }
}

/// Gives each stretch of speech a speaker by its voice and joins neighbours of the same speaker:
/// "Speaker 1 : ...", "Speaker 2 : ...". `segments` are (text, first sample, end sample).
#[cfg(test)]
fn remote_runs(
    segments: &[(String, usize, usize)],
    samples: &[f32],
    diarizer: &mut crate::diarize::Diarizer,
    prefix: &str,
) -> Vec<String> {
    remote_runs_timed(segments, samples, diarizer, prefix).into_iter().map(|(_, _, t)| t).collect()
}

/// Like `remote_runs`, with the first and last sample of each run.
fn remote_runs_timed(
    segments: &[(String, usize, usize)],
    samples: &[f32],
    diarizer: &mut crate::diarize::Diarizer,
    prefix: &str,
) -> Vec<(usize, usize, String)> {
    let mut runs: Vec<(usize, usize, usize, String)> = Vec::new();
    for (text, from, to) in segments {
        let id = diarizer.assign_audio(&samples[(*from).min(*to)..*to]);
        match runs.last_mut() {
            Some((last, _, end, t)) if *last == id => {
                t.push(' ');
                t.push_str(text);
                *end = *to;
            }
            _ => runs.push((id, *from, *to, text.clone())),
        }
    }
    runs.into_iter().map(|(id, from, to, t)| (from, to, format!("{prefix} {} : {t}", id + 1))).collect()
}

/// Runs of microphone speech by speaker: (first sample, last sample, line). Uses `assign_mic`.
fn mic_runs_timed(
    segments: &[(String, usize, usize)],
    samples: &[f32],
    diarizer: &mut crate::diarize::Diarizer,
    me: &str,
    others: &str,
) -> Vec<(usize, usize, String)> {
    let mut runs: Vec<(crate::diarize::MicVoice, usize, usize, String)> = Vec::new();
    for (text, from, to) in segments {
        let who = diarizer.assign_mic(&samples[(*from).min(*to)..*to]);
        match runs.last_mut() {
            Some((last, _, end, t)) if *last == who => {
                t.push(' ');
                t.push_str(text);
                *end = *to;
            }
            _ => runs.push((who, *from, *to, text.clone())),
        }
    }
    runs.into_iter()
        .map(|(who, from, to, t)| {
            let line = match who {
                crate::diarize::MicVoice::Me => format!("{me} : {t}"),
                crate::diarize::MicVoice::Other(id) => format!("{others} {} : {t}", id + 1),
            };
            (from, to, line)
        })
        .collect()
}

/// The words of a line worth comparing (three letters or more, lower case).
pub(crate) fn echo_words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric()).filter(|w| w.chars().count() >= 3).map(str::to_lowercase).collect()
}

/// Microphone lines are held back until the other track has been transcribed past them, so that a line
/// the microphone only heard from the speakers (the call itself, without headphones) can be dropped.
#[derive(Default)]
struct Echo {
    /// Text of the other track: (from, to, words, loudness), in seconds of the recording.
    remote: std::collections::VecDeque<(f32, f32, Vec<String>, f32)>,
    /// How far the other track has been transcribed.
    remote_until: f32,
    /// Microphone lines waiting: (from, to, line, loudness).
    waiting: std::collections::VecDeque<(f32, f32, String, f32)>,
    /// How far the microphone track has been transcribed.
    mic_until: f32,
}

/// Share of a microphone line's words said on the other track at the same time, from which it is an echo.
const ECHO_SHARE: f32 = 0.6;
/// Seconds of leeway between the two tracks.
const ECHO_SLACK: f32 = 3.0;
/// A microphone line is not held back longer than this behind the microphone track.
const ECHO_WAIT: f32 = 60.0;
/// A microphone line that is this many times louder than the same words on the other track is the original,
/// not an echo: the person recording, heard again by a colleague's microphone and sent back through the call
/// (a call heard through the speakers is quieter on the microphone than on the other track).
const ECHO_LOUDER: f32 = 2.0;

impl Echo {
    /// True when `line` (from..to seconds, `level` loud) repeats what the other track said at the same time,
    /// and is not clearly louder than that other copy.
    fn is_echo(&self, from: f32, to: f32, line: &str, level: f32) -> bool {
        let words = echo_words(split_time(line).1.split_once(" : ").map_or(line, |x| x.1));
        if words.len() < 3 {
            return false;
        }
        let near: Vec<&(f32, f32, Vec<String>, f32)> =
            self.remote.iter().filter(|(f, t, _, _)| *f <= to + ECHO_SLACK && *t >= from - ECHO_SLACK).collect();
        let heard: std::collections::HashSet<&str> =
            near.iter().flat_map(|(_, _, w, _)| w.iter().map(String::as_str)).collect();
        let same = words.iter().filter(|w| heard.contains(w.as_str())).count();
        if (same as f32 / words.len() as f32) < ECHO_SHARE {
            return false;
        }
        let other = near.iter().map(|r| r.3).fold(0.0f32, f32::max);
        level <= other * ECHO_LOUDER
    }

    /// Lines that can go out now (all of them when `all`), echoes left out and reported as notes.
    fn release(&mut self, all: bool) -> Vec<Event> {
        let mut out = Vec::new();
        while let Some((from, to, _, _)) = self.waiting.front() {
            let (from, to) = (*from, *to);
            if !all && to + 0.5 > self.remote_until && to + ECHO_WAIT > self.mic_until {
                break;
            }
            let (_, _, line, level) = self.waiting.pop_front().expect("front exists");
            if self.is_echo(from, to, &line, level) {
                out.push(Event::Note(format!("echo removed {}", time_tag(from))));
            } else {
                out.push(Event::Text(line));
            }
        }
        let keep_from = self.waiting.front().map_or(self.mic_until, |w| w.0) - 2.0 * ECHO_SLACK;
        while self.remote.front().is_some_and(|r| r.1 < keep_from) {
            self.remote.pop_front();
        }
        out
    }
}

/// The languages looked for in auto mode when none are named.
pub const AUTO_LANGUAGES: &[&str] = &["fr", "en"];
/// How much more likely a new language must be to win at once (out of 1, among the allowed languages).
const SWITCH_NOW: f32 = 0.6;
/// How much more likely it must be on two pieces in a row.
const SWITCH_TWICE: f32 = 0.2;

/// The language of each piece in auto mode: chosen among a few languages only, and changed only when the new
/// one clearly wins (at once by `SWITCH_NOW`, or on two pieces in a row by `SWITCH_TWICE`), so one noisy or
/// short piece cannot turn a French meeting into English (or Korean). The setting is "auto" (French and
/// English), "auto:fr,en,de" (those), or one language ("fr"), which is then never looked at.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LanguagePick {
    pub allowed: Vec<String>,
    pub current: Option<String>,
    leaning: Option<String>,
}

impl LanguagePick {
    pub fn new(setting: &str) -> LanguagePick {
        let s = setting.trim();
        if s.is_empty() || s == "auto" {
            return LanguagePick {
                allowed: AUTO_LANGUAGES.iter().map(|l| l.to_string()).collect(),
                ..Default::default()
            };
        }
        if let Some(list) = s.strip_prefix("auto:") {
            let allowed: Vec<String> =
                list.split(',').map(|l| l.trim().to_lowercase()).filter(|l| !l.is_empty()).collect();
            if !allowed.is_empty() {
                return LanguagePick { allowed, ..Default::default() };
            }
            return LanguagePick::new("auto");
        }
        LanguagePick { current: Some(s.to_string()), ..Default::default() }
    }

    /// True when the language is looked at on each piece.
    pub fn detects(&self) -> bool {
        !self.allowed.is_empty()
    }

    /// Takes the scores of the allowed languages for one piece and returns the language to write it in.
    pub fn next(&mut self, scores: &[(String, f32)]) -> Option<&str> {
        let total: f32 = scores.iter().map(|s| s.1.max(0.0)).sum();
        let share = |l: &str| {
            if total <= 0.0 {
                return 0.0;
            }
            scores.iter().find(|s| s.0 == l).map_or(0.0, |s| s.1.max(0.0) / total)
        };
        let best = scores.iter().max_by(|a, b| a.1.total_cmp(&b.1)).map(|s| s.0.clone());
        let Some(best) = best.filter(|_| total > 0.0) else { return self.current.as_deref() };
        match self.current.clone() {
            None => self.current = Some(best),
            Some(cur) if cur == best => self.leaning = None,
            Some(cur) => {
                let margin = share(&best) - share(&cur);
                if margin >= SWITCH_NOW || (margin >= SWITCH_TWICE && self.leaning.as_deref() == Some(&best)) {
                    self.current = Some(best);
                    self.leaning = None;
                } else if margin >= SWITCH_TWICE {
                    self.leaning = Some(best);
                } else {
                    self.leaning = None;
                }
            }
        }
        self.current.as_deref()
    }
}

/// Which program turns speech into text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Engine {
    Whisper,
    Parakeet,
}

/// Picks the engine for the next chunk.
/// - "whisper": always Whisper.
/// - "parakeet": Parakeet when its files are installed, Whisper otherwise.
/// - anything else ("auto"): Parakeet when its files are installed and the language is known to be French or
///   English; Whisper otherwise, and while the language is unknown. The vocabulary no longer keeps Parakeet out:
///   names are put right after the fact (`correct_vocabulary`), for both engines.
pub fn choose_engine(preference: &str, language: Option<&str>, _vocabulary: &str, parakeet_installed: bool) -> Engine {
    match preference {
        "whisper" => Engine::Whisper,
        "parakeet" if parakeet_installed => Engine::Parakeet,
        "parakeet" => Engine::Whisper,
        _ if parakeet_installed && matches!(language, Some("en" | "fr")) => Engine::Parakeet,
        _ => Engine::Whisper,
    }
}

/// Lower case without accents, letters and digits only: how two spellings are compared.
fn plain(word: &str) -> String {
    word.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'à' | 'â' | 'ä' | 'á' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'î' | 'ï' | 'í' => 'i',
            'ô' | 'ö' | 'ó' => 'o',
            'ù' | 'û' | 'ü' | 'ú' => 'u',
            'ç' => 'c',
            other => other,
        })
        .collect()
}

fn edits(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut prev = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let cur = row[j + 1];
            row[j + 1] = (prev + usize::from(ca != cb)).min(row[j] + 1).min(cur + 1);
            prev = cur;
        }
    }
    row[b.len()]
}

/// Puts the person's words back where the engine misspelt them ("Contosso" -> "Contoso", "orion" -> "Orion"):
/// a run of one to three words close to a term (same first letter; one change from 5 letters, two from 12;
/// a 4-letter term only gets its capitals back) is replaced by the term. Terms under 4 letters are left alone. Returns the text
/// and the number of corrections.
pub fn correct_vocabulary(text: &str, terms: &[String]) -> (String, usize) {
    let mut words: Vec<String> = text.split_whitespace().map(str::to_string).collect();
    let mut sorted: Vec<&String> = terms.iter().filter(|t| plain(t).chars().count() >= 4).collect();
    sorted.sort_by_key(|t| std::cmp::Reverse(t.split_whitespace().count()));
    let mut fixed = 0;
    let mut i = 0;
    while i < words.len() {
        for term in &sorted {
            let n = term.split_whitespace().count().max(1);
            if i + n > words.len() {
                continue;
            }
            let window = words[i..i + n].join(" ");
            let (got, want) = (plain(&window), plain(term));
            if got.is_empty() || got.chars().next() != want.chars().next() {
                continue;
            }
            let len = want.chars().count();
            let allowed = if len >= 12 { 2 } else { usize::from(len >= 5) };
            let core = window.trim_matches(|c: char| !c.is_alphanumeric());
            if edits(&got, &want) > allowed || core == term.as_str() {
                continue;
            }
            // keep the punctuation around the words
            let lead: String = window.chars().take_while(|c| !c.is_alphanumeric()).collect();
            let trail: String = {
                let t: Vec<char> = window.chars().rev().take_while(|c| !c.is_alphanumeric()).collect();
                t.into_iter().rev().collect()
            };
            words.splice(i..i + n, [format!("{lead}{term}{trail}")]);
            fixed += 1;
            break;
        }
        i += 1;
    }
    (words.join(" "), fixed)
}

/// The longest hint given to the model, in characters: whisper keeps about 224 tokens of it.
const MAX_PROMPT_CHARS: usize = 500;

/// The words the person typed (separated by commas, semicolons or lines), cleaned and without duplicates.
/// A line "Term = variant / variant" holds a term and the ways it is wrongly heard: only the term is a word.
pub fn vocabulary_terms(raw: &str) -> Vec<String> {
    let raw = &arrows_to_equals(raw);
    let mut out: Vec<String> = Vec::new();
    for t in raw.split([',', ';', '\n']) {
        let t = t.split('=').next().unwrap_or("");
        let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
        if !t.is_empty() && !out.iter().any(|o| o.to_lowercase() == t.to_lowercase()) {
            out.push(t);
        }
    }
    out
}

/// A glossary line may be written "Elio, Helio → Surelio" (the wrong spellings, then the right one): it is
/// turned into "Surelio = Elio / Helio", the form the rest of the code reads.
pub fn arrows_to_equals(raw: &str) -> String {
    raw.lines()
        .map(|line| {
            let Some((wrong, right)) = line.split_once('→').or_else(|| line.split_once("->")) else {
                return line.to_string();
            };
            let wrong: Vec<&str> = wrong.split([',', '/', ';']).map(str::trim).filter(|w| !w.is_empty()).collect();
            if wrong.is_empty() || right.trim().is_empty() {
                return line.to_string();
            }
            format!("{} = {}", right.trim(), wrong.join(" / "))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The terms and their wrong spellings: the lines "Term = variant / variant" of the vocabulary. The words of
/// a field are the person's own and live in their settings, never in the code.
pub fn vocabulary_aliases(raw: &str) -> Vec<(String, Vec<String>)> {
    let raw = &arrows_to_equals(raw);
    let mut out: Vec<(String, Vec<String>)> = Vec::new();
    for line in raw.lines() {
        let Some((term, variants)) = line.split_once('=') else { continue };
        let term = term.split_whitespace().collect::<Vec<_>>().join(" ");
        let variants: Vec<String> = variants
            .split(['/', ';'])
            .map(|v| v.split_whitespace().collect::<Vec<_>>().join(" "))
            .filter(|v| !v.is_empty())
            .collect();
        if !term.is_empty() && !variants.is_empty() {
            out.push((term, variants));
        }
    }
    out
}

/// Replaces every known wrong spelling by its term (whole words, any case). Returns the text and how many.
pub fn correct_aliases(text: &str, aliases: &[(String, Vec<String>)]) -> (String, usize) {
    let mut words: Vec<String> = text.split_whitespace().map(str::to_string).collect();
    let mut flat: Vec<(&str, Vec<String>)> = Vec::new();
    for (term, variants) in aliases {
        for v in variants {
            flat.push((term, v.split_whitespace().map(plain).collect()));
        }
    }
    flat.sort_by_key(|(_, v)| std::cmp::Reverse(v.len()));
    let mut fixed = 0;
    let mut i = 0;
    while i < words.len() {
        for (term, v) in &flat {
            let n = v.len();
            if n == 0 || i + n > words.len() {
                continue;
            }
            if words[i..i + n].iter().map(|w| plain(w)).eq(v.iter().cloned()) {
                let window = words[i..i + n].join(" ");
                let lead: String = window.chars().take_while(|c| !c.is_alphanumeric()).collect();
                let trail: String = {
                    let t: Vec<char> = window.chars().rev().take_while(|c| !c.is_alphanumeric()).collect();
                    t.into_iter().rev().collect()
                };
                words.splice(i..i + n, [format!("{lead}{term}{trail}")]);
                fixed += 1;
                break;
            }
        }
        i += 1;
    }
    (words.join(" "), fixed)
}

/// The hint handed to Whisper before the audio: the person's words, in order, cut at a whole word
/// before the limit. Empty when there is no vocabulary.
pub fn vocabulary_prompt(raw: &str) -> String {
    let mut prompt = String::new();
    for t in vocabulary_terms(raw) {
        let add = if prompt.is_empty() { t } else { format!(", {t}") };
        if prompt.chars().count() + add.chars().count() > MAX_PROMPT_CHARS {
            break;
        }
        prompt.push_str(&add);
    }
    prompt
}

fn words_of(text: &str) -> Vec<String> {
    text.split_whitespace()
        .map(|w| w.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase())
        .filter(|w| !w.is_empty())
        .collect()
}

/// On silence or noise, a model given a hint tends to repeat it: text made only of two or more of the
/// person's own words is that echo, not speech.
pub fn echoes_vocabulary(text: &str, terms: &[String]) -> bool {
    let words = words_of(text);
    if words.len() < 2 {
        return false;
    }
    let known: std::collections::HashSet<String> = terms.iter().flat_map(|t| words_of(t)).collect();
    words.iter().all(|w| known.contains(w))
}

/// Text Whisper invents on silence; never worth keeping.
pub fn is_noise(text: &str) -> bool {
    let t = text.trim();
    if t.is_empty() {
        return true;
    }
    let bracketed = (t.starts_with('[') && t.ends_with(']')) || (t.starts_with('(') && t.ends_with(')'));
    let lower = t.to_lowercase();
    // "...", "…", "-": nothing was said
    let no_words = !t.chars().any(char::is_alphanumeric);
    no_words
        || only_numbers(t)
        || bracketed
        || is_looping(t)
        || HALLUCINATIONS.iter().any(|p| lower.contains(p))
        || custom_hallucinations().iter().any(|p| lower.contains(p.as_str()))
}

/// "4. 5. 5. 6. 6. 7.": four numbers or more and nothing else is what a model writes on silence.
fn only_numbers(text: &str) -> bool {
    let words: Vec<&str> = text.split_whitespace().filter(|w| w.chars().any(char::is_alphanumeric)).collect();
    words.len() >= 4 && words.iter().all(|w| w.chars().all(|c| !c.is_alphabetic()))
}

/// Mean log-probability of the words of a piece under which it is thrown away on the microphone.
const MIN_LOGPROB: f32 = -1.0;

/// Phrases the person added to the list of hallucinations: one per line in `hallucinations.txt` in the app's
/// data folder, in lower case or not. Read once.
fn custom_hallucinations() -> &'static Vec<String> {
    static LIST: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
    LIST.get_or_init(|| {
        std::fs::read_to_string(crate::models::app_data().join("hallucinations.txt"))
            .ok()
            .map(|t| t.lines().map(|l| l.trim().to_lowercase()).filter(|l| !l.is_empty()).collect())
            .unwrap_or_default()
    })
}

/// The same sentence heard again and again on one track within `REPEAT_WINDOW` seconds is Whisper stuck on
/// noise ("Je ne suis pas content" fifteen times), not people: from the `REPEAT_MAX + 1`th time it is dropped.
const REPEAT_WINDOW: f32 = 60.0;
const REPEAT_MAX: usize = 2;

#[derive(Default)]
struct Repeats {
    /// Per track: (time in seconds, the sentence in lower case words) of what was kept lately.
    seen: HashMap<String, std::collections::VecDeque<(f32, String)>>,
}

impl Repeats {
    /// True when `text` said at `at` seconds on `track` is one repeat too many (and it is not remembered).
    fn too_many(&mut self, track: &str, at: f32, text: &str) -> bool {
        let norm = echo_words(text).join(" ");
        if norm.is_empty() {
            return false;
        }
        let q = self.seen.entry(track.to_string()).or_default();
        while q.front().is_some_and(|(t, _)| at - t > REPEAT_WINDOW) {
            q.pop_front();
        }
        if q.iter().filter(|(_, n)| *n == norm).count() >= REPEAT_MAX {
            return true;
        }
        q.push_back((at, norm));
        false
    }
}

/// Phrases Whisper learnt from subtitled videos and writes on silence or noise; never said in a meeting.
const HALLUCINATIONS: &[&str] = &[
    "thanks for watching",
    "thank you for watching",
    "please subscribe",
    "like and subscribe",
    "subscribe to my channel",
    "subtitles by",
    "transcribed by",
    "transcription by",
    "sous-titrage",
    "sous-titres réalisés",
    "sous-titres par",
    "sous-titres fait par",
    "amara.org",
    "merci d'avoir regardé",
    "merci de votre attention et à bientôt",
    "abonnez-vous",
    "n'oubliez pas de vous abonner",
    "la communauté d'amara",
    "altyazı",
    "altyazi",
    "sottotitoli",
    "untertitel",
    "subtítulos",
    "legendas pela",
    "字幕",
    "ご視聴ありがとう",
    "merci d'avoir regardé cette vidéo",
    "à bientôt pour une nouvelle vidéo",
    "n'hésitez pas à vous abonner",
    "www.",
];

/// Short phrases that are real speech in a meeting but that Whisper also writes on silence: kept only when
/// the model is fairly sure something was said.
const SILENCE_WORDS: &[&str] = &["merci", "merci beaucoup", "thank you", "thanks", "bye", "au revoir", "you", "okay"];

/// Above this "no speech" probability a segment is thrown away whatever it says; above `DOUBT` a short
/// phrase that Whisper also writes on silence is.
/// Loudness (RMS) below which a piece of the microphone, or of the other people's track, is not read at all.
const MIC_GATE: f32 = 0.0015;
const REMOTE_GATE: f32 = 0.003;
const NO_SPEECH: f32 = 0.8;
const DOUBT: f32 = 0.4;

/// Whether a segment of Whisper text, with the probability Whisper gives that nothing was said, is silence.
pub fn is_silence(text: &str, no_speech: f32) -> bool {
    if no_speech > NO_SPEECH {
        return true;
    }
    let bare: String =
        text.trim().trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase().replace(['.', '!', ',', '?'], "");
    no_speech > DOUBT && SILENCE_WORDS.contains(&bare.trim())
}

/// The longest stretch of the previous text given to Whisper as context, in characters (part of its ~224
/// tokens; the person's words come first).
const MAX_CONTEXT_CHARS: usize = 200;

/// The hint for the next piece: the person's words, then the end of what was just said on the same track, so
/// names and sentences cut by a piece boundary carry over. Cut at whole words.
pub fn context_prompt(vocabulary: &str, previous: &str) -> String {
    let tail: String = {
        let chars: Vec<char> = previous.trim().chars().collect();
        let start = chars.len().saturating_sub(MAX_CONTEXT_CHARS);
        let tail: String = chars[start..].iter().collect();
        if start > 0 {
            tail.split_once(' ').map_or(tail.clone(), |(_, rest)| rest.to_string())
        } else {
            tail
        }
    };
    match (vocabulary.is_empty(), tail.is_empty()) {
        (_, true) => vocabulary.to_string(),
        (true, false) => tail,
        (false, false) => format!("{vocabulary}. {tail}"),
    }
}

/// Words of a page that look like names (capitalised, not starting a sentence), to add to the vocabulary:
/// who attends, the client, the project. At most `max`, without duplicates.
pub fn names_in(text: &str, max: usize) -> Vec<String> {
    const COMMON: &[&str] = &[
        "The",
        "This",
        "That",
        "We",
        "You",
        "They",
        "Les",
        "Le",
        "La",
        "Des",
        "Une",
        "Un",
        "Nous",
        "Vous",
        "Ils",
        "Elles",
        "Pour",
        "Avec",
        "Dans",
        "Sur",
        "Par",
        "Mais",
        "Donc",
        "Notes",
        "Note",
        "Agenda",
        "Ordre",
        "Points",
        "Meeting",
        "Réunion",
        "Transcript",
        "Transcription",
        "Monday",
        "Tuesday",
        "Wednesday",
        "Thursday",
        "Friday",
        "Lundi",
        "Mardi",
        "Mercredi",
        "Jeudi",
        "Vendredi",
        "Required",
        "Optional",
        "Resource",
        "Organizer",
        "Organiser",
        "Accepted",
        "Declined",
        "Tentative",
        "Participants",
        "Attendees",
        "Teams",
        "Zoom",
        "Outlook",
    ];
    let mut out: Vec<String> = Vec::new();
    for line in text.lines() {
        let mut sentence_start = true;
        for raw in line.split_whitespace() {
            let w = raw.trim_matches(|c: char| !c.is_alphanumeric() && c != '-');
            let starts = sentence_start;
            sentence_start = raw.ends_with(['.', '!', '?']);
            let upper = w.chars().next().is_some_and(char::is_uppercase);
            if starts || !upper || w.chars().count() < 3 || COMMON.contains(&w) {
                continue;
            }
            if !out.iter().any(|o| o.eq_ignore_ascii_case(w)) {
                out.push(w.to_string());
                if out.len() >= max {
                    return out;
                }
            }
        }
    }
    out
}

/// Why a piece of text was thrown away, for the trace: "loop" (the same words over and over) or "noise".
fn drop_reason(text: &str) -> &'static str {
    if is_looping(text) {
        "loop"
    } else {
        "noise"
    }
}

/// Whisper sometimes gets stuck and repeats the same words; such text is never real speech.
pub fn is_looping(text: &str) -> bool {
    let words: Vec<String> = text
        .split_whitespace()
        .map(|w| w.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase())
        .filter(|w| !w.is_empty())
        .collect();
    if words.len() < 8 {
        return false;
    }
    // One word making up most of the chunk.
    let mut counts = std::collections::HashMap::new();
    for w in &words {
        *counts.entry(w.as_str()).or_insert(0usize) += 1;
    }
    if counts.values().any(|&c| c * 10 >= words.len() * 6) {
        return true;
    }
    // The same three words in a row, over and over.
    let mut tri = std::collections::HashMap::new();
    for t in words.windows(3) {
        *tri.entry(t).or_insert(0usize) += 1;
    }
    tri.values().any(|&c| c >= 4)
}

/// Why a whisper.cpp model file cannot be right: too small or without the GGML signature.
fn damaged_model(path: &Path) -> Option<String> {
    use std::io::Read;
    let len = std::fs::metadata(path).ok()?.len();
    let mut head = [0u8; 4];
    let _ = std::fs::File::open(path).ok()?.read_exact(&mut head);
    // "ggml", "ggjt" and "ggla" appear in the file as little endian numbers: lmgg, tjgg, algg.
    let known = [b"lmgg", b"tjgg", b"algg", b"GGUF"].contains(&&head);
    if len < 20_000_000 {
        Some(format!("only {} MB", len / 1_000_000))
    } else if !known {
        Some("not a model file".to_string())
    } else {
        None
    }
}

/// Voice activity (Silero): a part counts as speech above this probability.
const VAD_THRESHOLD: f32 = 0.5;
/// A pause this long (ms) ends a stretch of speech.
const VAD_SILENCE_MS: i32 = 300;
/// Kept around each stretch of speech (ms), so first and last syllables are not cut.
const VAD_PAD_MS: i32 = 200;

#[cfg(target_os = "macos")]
fn worker(
    model: &Path,
    language: &str,
    vocabulary: &str,
    engine: &str,
    vad: Option<&Path>,
    rx: &Receiver<Job>,
    etx: &Sender<Event>,
) {
    use parakeet_rs::Transcriber as _;
    use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters};
    // Keeps whisper.cpp from writing its progress and timing lines to the terminal.
    whisper_rs::install_logging_hooks();
    let fail = |m: String| {
        let _ = etx.send(Event::Failed(m));
    };
    let Some(path) = model.to_str() else { return fail("bad model path".into()) };
    // A damaged file is removed so the app offers to download it again.
    if let Some(problem) = damaged_model(model) {
        let _ = std::fs::remove_file(model);
        return fail(format!("the speech model file is damaged ({problem}): it was removed, download it again"));
    }
    // First on the GPU (Metal); if that fails on this Mac, again on the processor.
    let ctx = match WhisperContext::new_with_params(path, WhisperContextParameters::default()) {
        Ok(c) => c,
        Err(gpu_err) => {
            let mut cpu = WhisperContextParameters::default();
            cpu.use_gpu(false);
            match WhisperContext::new_with_params(path, cpu) {
                Ok(c) => c,
                Err(e) => {
                    return fail(format!(
                        "could not load the speech model ({gpu_err}; processor: {e}). Delete the model in Settings and download it again, or choose a smaller one"
                    ))
                }
            }
        }
    };
    let mut state = match ctx.create_state() {
        Ok(s) => s,
        Err(e) => return fail(e.to_string()),
    };
    let _ = etx.send(Event::Ready);
    let mut silero = vad
        .and_then(Path::to_str)
        .and_then(|p| whisper_rs::WhisperVadContext::new(p, whisper_rs::WhisperVadContextParams::new()).ok());
    let mut diarizer = crate::diarize::Diarizer::new();
    let known_voice = crate::voice::load();
    diarizer.set_me(known_voice.as_ref().map(|v| (v.vector.clone(), v.secs)));
    let mut echo = Echo::default();
    let mut repeats = Repeats::default();
    let mut limit = 0usize;
    let mut book = crate::book::Book::default();
    let mut among: Vec<String> = Vec::new();
    let mut offered: std::collections::HashSet<usize> = std::collections::HashSet::new();
    // In auto mode the language is looked at on every piece, among a few languages only (French and English by
    // default), and changed only when the new one clearly wins: see `LanguagePick`.
    let mut pick = LanguagePick::new(language);
    // Parakeet is loaded only when it is first needed (loading takes a couple of seconds and a lot of memory).
    let mut parakeet: Option<parakeet_rs::ParakeetTDT> = None;
    let mut parakeet_failed = false;
    let prompt = vocabulary_prompt(vocabulary);
    let terms = vocabulary_terms(vocabulary);
    let aliases = vocabulary_aliases(vocabulary);
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get().min(8)) as i32;
    while let Ok(job) = rx.recv() {
        // a voice with enough speech that sounds like someone of the voice book is offered their name once
        if !book.entries.is_empty() {
            for (i, v, secs) in diarizer.voices() {
                if secs >= 6.0 && offered.insert(i) {
                    if let Some((name, c)) = book.recognise(&v, &among) {
                        let _ = etx.send(Event::Suggest(i + 1, name.to_string(), c));
                    }
                }
            }
        }
        match job {
            Job::Limit(n) => limit = n,
            Job::Book(b, a) => {
                book = b;
                among = a;
            }
            Job::Finish(learn) => {
                for e in echo.release(true) {
                    let _ = etx.send(e);
                }
                // the voices found one stretch at a time, put together over the whole meeting
                let map = diarizer.consolidate(limit);
                let _ = etx.send(Event::Prints(diarizer.final_prints(&map)));
                let _ = etx.send(Event::Speakers(map));
                // what this meeting taught about the voice of the person recording, kept for the next ones;
                // only from a call, where the other people have their own track and cannot be taken for them
                if learn && diarizer.remote_seen {
                    if let Some((v, _, secs)) = diarizer.me() {
                        if let Some(new) = crate::voice::learn(known_voice.as_ref(), v, secs) {
                            if crate::voice::save(&new).is_ok() {
                                let _ = etx.send(Event::Note(format!("voice learnt ({secs:.0} s)")));
                            }
                        }
                    }
                }
                let _ = etx.send(Event::Done);
            }
            Job::Chunk(mut samples, who, start) => {
                let mut info = crate::trace::ChunkTrace {
                    at: start,
                    secs: samples.len() as f32 / crate::SAMPLE_RATE as f32,
                    ..Default::default()
                };
                let end = start + info.secs;
                // how far each track has been transcribed, for the echo check; the text is added below
                let moved = |echo: &mut Echo| {
                    match &who {
                        Speaker::Mic(..) => echo.mic_until = echo.mic_until.max(end),
                        Speaker::Remote(_) => echo.remote_until = echo.remote_until.max(end),
                        _ => {}
                    }
                    echo.release(false)
                };
                // Whisper wants at least one second of audio.
                if samples.len() < crate::SAMPLE_RATE * 11 / 10 {
                    samples.resize(crate::SAMPLE_RATE * 11 / 10, 0.0);
                }
                // a track nearly silent all meeting (the system track of a meeting held in one room) reads noise as
                // speech: the other people's track needs a little more than a hiss to be read
                let gate = if matches!(who, Speaker::Remote(_)) { REMOTE_GATE } else { MIC_GATE };
                if crate::chunker::rms(&samples) < gate {
                    let _ = etx.send(Event::Chunk(info));
                    for e in moved(&mut echo) {
                        let _ = etx.send(e);
                    }
                    continue; // silence: nothing to transcribe
                }
                // who speaks, and where: no voice, no engine (Whisper and Parakeet alike)
                let regions = silero
                    .as_mut()
                    .and_then(|v| {
                        let mut vp = whisper_rs::WhisperVadParams::new();
                        vp.set_threshold(VAD_THRESHOLD);
                        vp.set_min_silence_duration(VAD_SILENCE_MS);
                        vp.set_speech_pad(VAD_PAD_MS);
                        let found = v.segments_from_samples(vp, &samples).ok()?;
                        // times come in hundredths of a second
                        let at = |cs: f32| (cs.max(0.0) * crate::SAMPLE_RATE as f32 / 100.0) as usize;
                        Some(
                            (0..found.num_segments())
                                .filter_map(|i| found.get_segment(i))
                                .map(|s| (at(s.start), at(s.end)))
                                .collect::<crate::speech::Regions>(),
                        )
                    })
                    .unwrap_or_else(|| crate::speech::voiced_regions(&samples, gate));
                if regions.is_empty() {
                    info.dropped.push("no voice".into());
                    let _ = etx.send(Event::Chunk(info));
                    for e in moved(&mut echo) {
                        let _ = etx.send(e);
                    }
                    continue;
                }
                if pick.detects() && (samples.len() >= 2 * crate::SAMPLE_RATE || pick.current.is_none()) {
                    let n = threads as usize;
                    if let Ok((_, probs)) = state.pcm_to_mel(&samples, n).and_then(|()| state.lang_detect(0, n)) {
                        let scores: Vec<(String, f32)> = pick
                            .allowed
                            .iter()
                            .filter_map(|l| {
                                let id = whisper_rs::get_lang_id(l)?;
                                Some((l.clone(), probs.get(id as usize).copied().unwrap_or(0.0)))
                            })
                            .collect();
                        let before = pick.current.clone();
                        pick.next(&scores);
                        if let (Some(a), Some(b)) = (before, pick.current.as_deref()) {
                            if a != b {
                                let _ = etx.send(Event::Note(format!("language {a} -> {b} {}", time_tag(start))));
                            }
                        }
                    }
                }
                let locked = pick.current.clone();
                let track_key = match &who {
                    Speaker::Unknown => String::new(),
                    Speaker::Named(l) => format!("n:{l}"),
                    Speaker::Remote(p) => format!("r:{p}"),
                    Speaker::Mic(..) => "m:".to_string(),
                };
                let mut text = String::new();
                let mut segments: Vec<(String, usize, usize)> = Vec::new();
                let want_parakeet = choose_engine(
                    engine,
                    locked.as_deref(),
                    vocabulary,
                    crate::models::parakeet_installed() && !parakeet_failed,
                ) == Engine::Parakeet;
                if want_parakeet && parakeet.is_none() {
                    let dir = crate::models::parakeet_dir();
                    match parakeet_rs::ParakeetTDT::from_pretrained(dir.to_string_lossy().as_ref(), None) {
                        Ok(p) => parakeet = Some(p),
                        // The files are damaged or the engine will not start: go on with Whisper.
                        Err(_) => parakeet_failed = true,
                    }
                }
                if let (true, Some(pk)) = (want_parakeet, parakeet.as_mut()) {
                    let result = match pk.transcribe_samples(
                        samples.clone(),
                        crate::SAMPLE_RATE as u32,
                        1,
                        Some(parakeet_rs::TimestampMode::Sentences),
                    ) {
                        Ok(r) => r,
                        Err(e) => return fail(e.to_string()),
                    };
                    let at = |t: f32| ((t.max(0.0) * crate::SAMPLE_RATE as f32) as usize).min(samples.len());
                    info.engine = "parakeet".into();
                    info.language = locked.clone().unwrap_or_default();
                    for tok in result.tokens {
                        let s = tok.text.trim().to_string();
                        if is_noise(&s) {
                            if !s.is_empty() {
                                info.dropped.push(drop_reason(&s).into());
                            }
                            continue;
                        }
                        if !crate::speech::heard(&regions, at(tok.start), at(tok.end), crate::SAMPLE_RATE / 2) {
                            info.dropped.push("no voice".into());
                            continue;
                        }
                        if repeats.too_many(&track_key, start + tok.start.max(0.0), &s) {
                            info.dropped.push("repeat".into());
                            continue;
                        }
                        if !text.is_empty() {
                            text.push(' ');
                        }
                        text.push_str(&s);
                        segments.push((s, at(tok.start), at(tok.end)));
                    }
                } else {
                    let mut params = FullParams::new(SamplingStrategy::BeamSearch { beam_size: 3, patience: -1.0 });
                    params.set_n_threads(threads);
                    params.set_translate(false);
                    params.set_print_special(false);
                    params.set_print_progress(false);
                    params.set_print_realtime(false);
                    params.set_print_timestamps(false);
                    params.set_suppress_blank(true);
                    params.set_no_speech_thold(0.6);
                    // Whisper's own guards against stuck or invented text: a piece is read again when its words are
                    // improbable (log-probability) or repeat themselves (entropy, the compression test), and the
                    // text of the piece before is never fed back in
                    params.set_logprob_thold(-1.0);
                    params.set_entropy_thold(2.4);
                    params.set_no_context(true);
                    params.set_language(locked.as_deref());
                    let hint = context_prompt(&prompt, "");
                    if !hint.is_empty() {
                        params.set_initial_prompt(&hint);
                    }
                    // the Silero model finds where people speak; Whisper then reads only those parts
                    let vad_path = vad.and_then(Path::to_str);
                    if let Some(v) = vad_path {
                        let mut vp = whisper_rs::WhisperVadParams::new();
                        vp.set_threshold(VAD_THRESHOLD);
                        vp.set_min_silence_duration(VAD_SILENCE_MS);
                        vp.set_speech_pad(VAD_PAD_MS);
                        // the path first: whisper-rs refuses VAD without a model
                        params.set_vad_model_path(Some(v));
                        params.enable_vad(true);
                        params.set_vad_params(vp);
                    }
                    if let Err(e) = state.full(params, &samples) {
                        return fail(e.to_string());
                    }
                    info.engine = if vad_path.is_some() { "whisper+vad" } else { "whisper" }.into();
                    for seg in state.as_iter() {
                        let s = seg.to_string();
                        let mut silent = is_silence(&s, seg.no_speech_probability());
                        // words the model itself finds improbable, on the microphone, are not kept
                        if matches!(who, Speaker::Mic(..)) && seg.n_tokens() > 0 {
                            let sum: f32 =
                                (0..seg.n_tokens()).filter_map(|i| seg.get_token(i)).map(|t| t.token_data().plog).sum();
                            silent |= sum / (seg.n_tokens() as f32) < MIN_LOGPROB;
                        }
                        if is_noise(&s) && !s.trim().is_empty() {
                            info.dropped.push(drop_reason(&s).into());
                        } else if silent {
                            info.dropped.push("silence".into());
                        } else if echoes_vocabulary(&s, &terms) {
                            info.dropped.push("vocabulary".into());
                        }
                        let said_at = start + seg.start_timestamp().max(0) as f32 / 100.0;
                        let again = !is_noise(&s) && !silent && repeats.too_many(&track_key, said_at, &s);
                        if again {
                            info.dropped.push("repeat".into());
                        }
                        if !is_noise(&s) && !silent && !again && !echoes_vocabulary(&s, &terms) {
                            if !text.is_empty() {
                                text.push(' ');
                            }
                            text.push_str(s.trim());
                            // whisper counts time in hundredths of a second
                            let at = |t: i64| (t.max(0) as usize * crate::SAMPLE_RATE / 100).min(samples.len());
                            segments.push((s.trim().to_string(), at(seg.start_timestamp()), at(seg.end_timestamp())));
                        }
                    }
                    // the language this piece was written in: the one chosen, or what Whisper found by itself
                    let detected = whisper_rs::get_lang_str(state.full_lang_id_from_state()).map(str::to_string);
                    info.language = locked.clone().or(detected).unwrap_or_default();
                }
                // the person's words, put right for both engines
                if !terms.is_empty() {
                    for seg in segments.iter_mut() {
                        let (fixed, n) = correct_aliases(&seg.0, &aliases);
                        let (fixed, m) = correct_vocabulary(&fixed, &terms);
                        seg.0 = fixed;
                        info.corrected += n + m;
                    }
                    if info.corrected > 0 {
                        text = segments.iter().map(|x| x.0.as_str()).collect::<Vec<_>>().join(" ");
                    }
                }
                info.chars = text.chars().count();
                let _ = etx.send(Event::Chunk(info));
                if text.is_empty() {
                    for e in moved(&mut echo) {
                        let _ = etx.send(e);
                    }
                    continue;
                }
                // when the first words of the chunk are said, in the recording
                let sr = crate::SAMPLE_RATE as f32;
                let tag = |first: usize| time_tag(start + first as f32 / sr);
                match &who {
                    Speaker::Unknown => {
                        let first = segments.first().map_or(0, |s| s.1);
                        let _ = etx.send(Event::Text(format!("{} {text}", tag(first))));
                    }
                    Speaker::Named(l) => {
                        let first = segments.first().map_or(0, |s| s.1);
                        let _ = etx.send(Event::Text(format!("{} {}", tag(first), labeled(Some(l), text))));
                    }
                    Speaker::Remote(prefix) => {
                        diarizer.remote_seen = true;
                        for (first, last, run) in remote_runs_timed(&segments, &samples, &mut diarizer, prefix) {
                            let (a, b) = (start + first as f32 / sr, start + last as f32 / sr);
                            let level = crate::chunker::rms(&samples[first.min(last)..last.min(samples.len())]);
                            echo.remote.push_back((a, b, echo_words(&run), level));
                            let _ = etx.send(Event::Text(format!("{} {run}", tag(first))));
                        }
                    }
                    Speaker::Mic(me, others) => {
                        for (first, last, run) in mic_runs_timed(&segments, &samples, &mut diarizer, me, others) {
                            let (from, to) = (start + first as f32 / sr, start + last as f32 / sr);
                            let level = crate::chunker::rms(&samples[first.min(last)..last.min(samples.len())]);
                            echo.waiting.push_back((from, to, format!("{} {run}", tag(first)), level));
                        }
                    }
                }
                for e in moved(&mut echo) {
                    let _ = etx.send(e);
                }
            }
        }
    }
}

#[cfg(not(target_os = "macos"))]
fn worker(
    _model: &Path,
    _language: &str,
    _vocabulary: &str,
    _engine: &str,
    _vad: Option<&Path>,
    _rx: &Receiver<Job>,
    etx: &Sender<Event>,
) {
    let _ = etx.send(Event::Failed("transcription is only available on macOS".into()));
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_glossary_line_with_an_arrow_is_read_like_the_equals_form() {
        let raw = "Elio, Helio → Surelio\nEUDR -> EUDR regulation\nJulie";
        assert_eq!(
            vocabulary_aliases(raw),
            vec![
                ("Surelio".to_string(), vec!["Elio".to_string(), "Helio".to_string()]),
                ("EUDR regulation".to_string(), vec!["EUDR".to_string()]),
            ]
        );
        assert_eq!(vocabulary_terms(raw), vec!["Surelio", "EUDR regulation", "Julie"]);
    }

    use super::*;

    #[test]
    fn the_call_heard_again_on_the_microphone_is_left_out_and_real_lines_go_out_in_time() {
        let mut e = Echo::default();
        e.waiting.push_back((10.0, 14.0, "[00:10] Me : bonjour tout le monde, on commence le budget".into(), 0.01));
        e.waiting.push_back((20.0, 23.0, "[00:20] Me : je pense que c'est une excellente idée".into(), 0.01));
        e.mic_until = 25.0;
        assert!(e.release(false).is_empty(), "held until the other track is done");
        e.remote.push_back((9.0, 15.0, echo_words("Bonjour tout le monde, on commence le budget"), 0.05));
        e.remote_until = 30.0;
        let out = e.release(false);
        assert_eq!(out.len(), 2);
        assert!(matches!(&out[0], Event::Note(n) if n.contains("echo")), "{out:?}");
        assert!(matches!(&out[1], Event::Text(t) if t.contains("excellente")), "{out:?}");
    }

    #[test]
    fn my_voice_on_the_microphone_is_not_an_echo_of_its_copy_on_the_other_track() {
        // case C: a colleague's microphone sends my voice back through the call, quieter than the original
        let mut e = Echo::default();
        e.waiting.push_back((10.0, 14.0, "[00:10] Me : bonjour tout le monde, on commence le budget".into(), 0.08));
        e.remote.push_back((10.5, 14.5, echo_words("bonjour tout le monde on commence le budget"), 0.01));
        e.mic_until = 30.0;
        e.remote_until = 30.0;
        let out = e.release(false);
        assert!(matches!(&out[0], Event::Text(t) if t.contains("Me :")), "{out:?}");
        // the call heard through the speakers: quieter on the microphone than on the other track, so it goes
        let mut e = Echo::default();
        e.waiting.push_back((10.0, 14.0, "[00:10] Me : bonjour tout le monde, on commence le budget".into(), 0.01));
        e.remote.push_back((9.0, 15.0, echo_words("bonjour tout le monde on commence le budget"), 0.05));
        e.mic_until = 30.0;
        e.remote_until = 30.0;
        assert!(matches!(&e.release(false)[0], Event::Note(_)));
    }

    #[test]
    fn a_sentence_heard_again_and_again_is_dropped_after_two_times() {
        let mut r = Repeats::default();
        assert!(!r.too_many("m:", 10.0, "Je ne suis pas content."));
        assert!(!r.too_many("m:", 20.0, "Je ne suis pas content"));
        assert!(r.too_many("m:", 30.0, "je ne suis pas content !"));
        // another track, another sentence, or much later: kept
        assert!(!r.too_many("r:", 31.0, "Je ne suis pas content"));
        assert!(!r.too_many("m:", 32.0, "On commence par le budget"));
        assert!(!r.too_many("m:", 120.0, "Je ne suis pas content"));
    }

    #[test]
    fn a_run_of_numbers_alone_is_not_speech_but_a_sentence_with_numbers_is() {
        assert!(is_noise("4. 5. 5. 6. 6. 7."));
        assert!(!is_noise("On a 4 sites et 5 clients."));
        assert!(!is_noise("12, 15."));
    }

    #[test]
    fn dots_and_foreign_subtitle_credits_are_not_speech() {
        for t in ["...", "…", " - ", "Altyazı M.K.", "Sottotitoli creati dalla comunità", "字幕由Amara.org社区提供"]
        {
            assert!(is_noise(t), "{t}");
        }
        assert!(!is_noise("On commence par le budget."));
    }

    #[test]
    fn a_line_is_not_held_back_forever_when_the_other_track_lags() {
        let mut e = Echo::default();
        e.waiting.push_back((10.0, 14.0, "[00:10] Me : une phrase assez longue pour compter".into(), 0.01));
        e.mic_until = 30.0;
        assert!(e.release(false).is_empty());
        e.mic_until = 80.0;
        assert_eq!(e.release(false).len(), 1);
        e.waiting.push_back((90.0, 92.0, "[01:30] Me : oui".into(), 0.01));
        assert!(matches!(&e.release(true)[0], Event::Text(_)), "short lines are never echoes");
    }

    #[test]
    fn the_language_changes_only_when_the_new_one_clearly_wins() {
        let sc = |fr: f32, en: f32| vec![("fr".to_string(), fr), ("en".to_string(), en)];
        let mut p = LanguagePick::new("auto");
        assert_eq!(p.allowed, ["fr", "en"]);
        assert_eq!(p.next(&sc(0.3, 0.2)), Some("fr"), "the first piece decides");
        assert_eq!(p.next(&sc(0.25, 0.3)), Some("fr"), "a small lead does nothing");
        assert_eq!(p.next(&sc(0.3, 0.6)), Some("fr"), "a clear lead once: leaning only");
        assert_eq!(p.next(&sc(0.3, 0.6)), Some("en"), "twice in a row: changed");
        assert_eq!(p.next(&sc(0.9, 0.05)), Some("fr"), "an overwhelming lead changes at once");
        assert_eq!(p.next(&sc(0.0, 0.0)), Some("fr"), "no scores: kept");
    }

    #[test]
    fn the_language_setting_is_read() {
        assert!(!LanguagePick::new("fr").detects());
        assert_eq!(LanguagePick::new("fr").current.as_deref(), Some("fr"));
        assert_eq!(LanguagePick::new("auto:fr, en ,de").allowed, ["fr", "en", "de"]);
        assert_eq!(LanguagePick::new("auto:").allowed, ["fr", "en"]);
    }

    #[test]
    fn video_subtitles_and_doubtful_short_words_are_silence_but_real_speech_is_kept() {
        assert!(is_noise("Sous-titres réalisés par la communauté d'Amara.org"));
        assert!(is_noise("Merci d'avoir regardé cette vidéo !"));
        assert!(is_noise("N'oubliez pas de vous abonner"));
        assert!(!is_noise("Merci pour le point sur le budget."));
        assert!(is_silence("Merci.", 0.5), "a lone thanks the model doubts");
        assert!(!is_silence("Merci.", 0.1), "a lone thanks really said");
        assert!(!is_silence("On valide le budget.", 0.5));
        assert!(is_silence("On valide le budget.", 0.9));
    }

    #[test]
    fn the_context_carries_the_end_of_the_last_piece_after_the_words() {
        assert_eq!(context_prompt("", ""), "");
        assert_eq!(context_prompt("Contoso", ""), "Contoso");
        assert_eq!(context_prompt("", "on parle du budget"), "on parle du budget");
        assert_eq!(context_prompt("Contoso", "on parle du budget"), "Contoso. on parle du budget");
        let long = "mot ".repeat(100);
        let c = context_prompt("", &long);
        assert!(c.chars().count() <= MAX_CONTEXT_CHARS && c.starts_with("mot"), "{c}");
    }

    #[test]
    fn names_are_taken_from_the_page_but_not_sentence_starts_or_common_words() {
        let page =
            "Réunion avec Amélie Dupont et Thomas.\nParticipants: Julie, Sabrina\nOn parle de Contoso et du ORION.";
        let n = names_in(page, 10);
        assert_eq!(n, ["Amélie", "Dupont", "Thomas", "Julie", "Sabrina", "Contoso", "ORION"], "{n:?}");
        assert_eq!(names_in(page, 2).len(), 2);
    }

    #[test]
    fn misspelt_names_of_the_vocabulary_are_put_right_and_other_words_are_left_alone() {
        let terms: Vec<String> =
            ["Contoso", "Minergie", "Orion", "Alpha Ventilation", "ABC"].iter().map(|s| s.to_string()).collect();
        let (t, n) = correct_vocabulary("On a vu Contosso et orion, puis alpha ventilations.", &terms);
        assert_eq!(t, "On a vu Contoso et Orion, puis Alpha Ventilation.");
        assert_eq!(n, 3);
        let (t, n) = correct_vocabulary("Une énergie minérale et des orages.", &terms);
        assert_eq!((t.as_str(), n), ("Une énergie minérale et des orages.", 0), "close but not the same word");
        assert_eq!(correct_vocabulary("Contoso Minergie ABC ekz", &terms).1, 0, "short terms are left alone");
    }

    #[test]
    fn a_time_tag_is_written_and_read_back() {
        assert_eq!(time_tag(0.0), "[00:00]");
        assert_eq!(time_tag(751.4), "[12:31]");
        assert_eq!(time_tag(4351.0), "[1:12:31]");
        assert_eq!(split_time("[12:31] Me : hi"), (Some("[12:31]"), "Me : hi"));
        assert_eq!(split_time("[1:12:31] hi"), (Some("[1:12:31]"), "hi"));
        assert_eq!(split_time("Me : hi"), (None, "Me : hi"));
        assert_eq!(split_time("[note] Me : hi"), (None, "[note] Me : hi"));
        assert_eq!(split_time("[12] x"), (None, "[12] x"));
    }

    #[test]
    fn each_voice_gets_its_own_number_and_neighbours_of_one_voice_are_joined() {
        use crate::diarize::tests::voice;
        let sr = crate::SAMPLE_RATE;
        // man (3 s), the same man (3 s), a woman (3 s), the man again (3 s)
        let mut audio = Vec::new();
        for (f0, tract, seed) in [(115.0, 1.0, 1), (115.0, 1.0, 2), (210.0, 1.17, 3), (115.0, 1.0, 4)] {
            audio.extend(voice(f0, tract, seed, 3.0));
        }
        let segs: Vec<(String, usize, usize)> =
            (0..4).map(|i| (format!("part {i}"), i * 3 * sr, (i + 1) * 3 * sr)).collect();
        let mut d = crate::diarize::Diarizer::default();
        let out = remote_runs(&segs, &audio, &mut d, "Speaker");
        assert_eq!(out, vec!["Speaker 1 : part 0 part 1", "Speaker 2 : part 2", "Speaker 1 : part 3"]);
        // the numbers last for the whole meeting: the woman is still number 2 in the next chunk
        let next = vec![("again".to_string(), 0, 3 * sr)];
        let out = remote_runs(&next, &voice(210.0, 1.17, 5, 3.0), &mut d, "Speaker");
        assert_eq!(out, vec!["Speaker 2 : again"]);
    }

    /// The whole way, on this Mac: two real voices speak, Whisper transcribes, and each sentence comes
    /// back under the right speaker number. Skipped without the "base" speech model or the voices.
    #[cfg(target_os = "macos")]
    #[test]
    fn two_real_voices_in_one_recording_come_back_as_speaker_1_and_2() {
        use std::process::Command;
        let model = crate::models::WhisperModel::by_id("base").unwrap();
        if !model.installed() {
            eprintln!("speech model not installed: test skipped");
            return;
        }
        let dir = std::env::temp_dir().join(format!("nc-e2e-voices-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let say = |n: usize, voice: &str, text: &str| -> Option<Vec<f32>> {
            let (aiff, wav) = (dir.join(format!("{n}.aiff")), dir.join(format!("{n}.wav")));
            let a = Command::new("say").args(["-v", voice, "-o"]).arg(&aiff).arg(text).output().ok()?;
            let b = Command::new("afconvert")
                .args(["-f", "WAVE", "-d", "LEF32@16000", "-c", "1"])
                .arg(&aiff)
                .arg(&wav)
                .output()
                .ok()?;
            if !a.status.success() || !b.status.success() {
                return None;
            }
            let bytes = std::fs::read(&wav).ok()?;
            let at = bytes.windows(4).position(|w| w == b"data")? + 8;
            Some(bytes[at..].as_chunks::<4>().0.iter().map(|c| f32::from_le_bytes(*c)).collect())
        };
        let lines = [
            ("Thomas", "Bonjour à tous, nous allons commencer la réunion par le point sur le budget."),
            ("Amélie", "Merci Thomas, je pense que le projet avance bien et que nous serons prêts à temps."),
            ("Thomas", "Parfait, alors nous validons le calendrier et nous passons à la suite de l'ordre du jour."),
        ];
        let mut audio: Vec<f32> = Vec::new();
        for (n, (voice, text)) in lines.iter().enumerate() {
            let Some(part) = say(n, voice, text) else {
                eprintln!("voice {voice} not available: test skipped");
                let _ = std::fs::remove_dir_all(&dir);
                return;
            };
            audio.extend(vec![0.0; crate::SAMPLE_RATE / 2]);
            audio.extend(part);
        }
        let _ = std::fs::remove_dir_all(&dir);
        let t = Transcriber::start(&model.path(), "fr");
        t.push_remote(audio, "Speaker");
        t.finish();
        let mut texts: Vec<String> = Vec::new();
        let start = std::time::Instant::now();
        loop {
            match t.events.recv_timeout(std::time::Duration::from_secs(120)) {
                Ok(Event::Text(x)) => texts.push(x),
                Ok(Event::Done) => break,
                Ok(Event::Failed(e)) => panic!("transcription failed: {e}"),
                Ok(
                    Event::Ready
                    | Event::Chunk(_)
                    | Event::Note(_)
                    | Event::Speakers(_)
                    | Event::Suggest(..)
                    | Event::Prints(_),
                ) => {}
                Err(_) => panic!("no answer after {:?}", start.elapsed()),
            }
        }
        let who: Vec<&str> = texts.iter().map(|x| split_time(x).1.split(" : ").next().unwrap()).collect();
        assert!(texts.iter().all(|x| split_time(x).0.is_some()), "every line has its time: {texts:?}");
        assert_eq!(who, vec!["Speaker 1", "Speaker 2", "Speaker 1"], "{texts:?}");
        assert!(texts[0].to_lowercase().contains("budget") && texts[1].to_lowercase().contains("projet"), "{texts:?}");
    }

    /// Real voice, real model: the person's own words are spelled as typed. Skipped without the "base"
    /// speech model or the voice.
    #[cfg(target_os = "macos")]
    #[test]
    fn the_custom_vocabulary_changes_how_rare_names_are_written() {
        use std::process::Command;
        let model = crate::models::WhisperModel::by_id("base").unwrap();
        if !model.installed() {
            eprintln!("speech model not installed: test skipped");
            return;
        }
        let dir = std::env::temp_dir().join(format!("nc-e2e-vocab-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let (aiff, wav) = (dir.join("v.aiff"), dir.join("v.wav"));
        let text = "Le dossier de non-conformité de la villa Orion à Lausanne est certifié Minergie, \
                    et l'entreprise Acme-Clima doit refaire la ventilation.";
        let ok =
            Command::new("say").args(["-v", "Thomas", "-o"]).arg(&aiff).arg(text).output().map(|o| o.status.success());
        let conv = Command::new("afconvert")
            .args(["-f", "WAVE", "-d", "LEF32@16000", "-c", "1"])
            .arg(&aiff)
            .arg(&wav)
            .output()
            .map(|o| o.status.success());
        let bytes = match (ok, conv, std::fs::read(&wav)) {
            (Ok(true), Ok(true), Ok(b)) => b,
            _ => {
                eprintln!("voice not available: test skipped");
                let _ = std::fs::remove_dir_all(&dir);
                return;
            }
        };
        let _ = std::fs::remove_dir_all(&dir);
        let at = bytes.windows(4).position(|w| w == b"data").unwrap() + 8;
        let audio: Vec<f32> = bytes[at..].as_chunks::<4>().0.iter().map(|c| f32::from_le_bytes(*c)).collect();
        let run = |vocabulary: &str| -> String {
            let t = Transcriber::start_with(&model.path(), "fr", vocabulary);
            t.push(audio.clone());
            t.finish();
            let mut out = String::new();
            loop {
                match t.events.recv_timeout(std::time::Duration::from_secs(120)) {
                    Ok(Event::Text(x)) => {
                        out.push_str(&x);
                        out.push(' ');
                    }
                    Ok(Event::Done) => break,
                    Ok(Event::Failed(e)) => panic!("transcription failed: {e}"),
                    Ok(
                        Event::Ready
                        | Event::Chunk(_)
                        | Event::Note(_)
                        | Event::Speakers(_)
                        | Event::Suggest(..)
                        | Event::Prints(_),
                    ) => {}
                    Err(_) => panic!("no answer"),
                }
            }
            out
        };
        let without = run("");
        let with = run("Orion, Minergie, Acme-Clima, Lausanne");
        eprintln!("without vocabulary: {without}\nwith vocabulary:    {with}");
        let hits = |s: &str| ["Orion", "Minergie", "Acme-Clima", "Lausanne"].iter().filter(|w| s.contains(*w)).count();
        assert!(hits(&with) >= hits(&without), "the vocabulary made it worse: {without:?} / {with:?}");
        // the small test model still gets some accented names wrong; the vocabulary must at least fix some
        assert!(
            hits(&with) >= 2 && hits(&with) > hits(&without),
            "the vocabulary did not help: {without:?} / {with:?}"
        );
    }

    #[test]
    fn the_speaker_label_is_added_only_when_there_is_one() {
        assert_eq!(labeled(Some("Me"), "hello".into()), "Me : hello");
        assert_eq!(labeled(Some(""), "hello".into()), "hello");
        assert_eq!(labeled(None, "hello".into()), "hello");
    }

    #[test]
    fn the_vocabulary_is_cleaned_and_kept_in_order() {
        assert_eq!(
            vocabulary_terms("Orion, Minergie ;  Acme-Clima\n\n orion ,, Dupont  Menuiserie "),
            vec!["Orion", "Minergie", "Acme-Clima", "Dupont Menuiserie"]
        );
        assert_eq!(vocabulary_prompt("Orion, Minergie"), "Orion, Minergie");
        assert_eq!(vocabulary_prompt("  ,  "), "");
        assert_eq!(vocabulary_prompt(""), "");
    }

    #[test]
    fn the_hint_is_cut_at_a_whole_word_under_the_limit() {
        let raw: String = (0..200).map(|i| format!("terme{i}")).collect::<Vec<_>>().join(", ");
        let p = vocabulary_prompt(&raw);
        assert!(p.chars().count() <= MAX_PROMPT_CHARS);
        assert!(p.starts_with("terme0, terme1"));
        assert!(!p.ends_with(','));
        let last = p.rsplit(", ").next().unwrap();
        assert!(raw.split(", ").any(|t| t == last), "{last}");
    }

    #[test]
    fn a_repeated_hint_is_dropped_but_real_speech_is_kept() {
        let terms = vocabulary_terms("Orion, Minergie, Acme-Clima");
        assert!(echoes_vocabulary("Orion, Minergie, Acme-Clima.", &terms));
        assert!(echoes_vocabulary("Minergie Orion", &terms));
        // one word alone can be said for real
        assert!(!echoes_vocabulary("Orion.", &terms));
        assert!(!echoes_vocabulary("Le dossier Orion est prêt.", &terms));
        assert!(!echoes_vocabulary("Bonjour à tous", &[]));
    }

    #[test]
    fn the_engine_is_chosen_from_the_preference_the_language_and_the_vocabulary() {
        use Engine::*;
        // automatic: Parakeet for known French or English when installed, vocabulary or not
        assert_eq!(choose_engine("auto", Some("en"), "", true), Parakeet);
        assert_eq!(choose_engine("auto", Some("fr"), "", true), Parakeet);
        assert_eq!(choose_engine("auto", Some("de"), "", true), Whisper);
        assert_eq!(choose_engine("auto", None, "", true), Whisper, "language not known yet");
        assert_eq!(choose_engine("auto", Some("en"), "Orion, Minergie", true), Parakeet);
        assert_eq!(choose_engine("auto", Some("en"), "", false), Whisper, "not downloaded");
        // forced
        assert_eq!(choose_engine("whisper", Some("en"), "", true), Whisper);
        assert_eq!(choose_engine("parakeet", Some("fr"), "Orion", true), Parakeet);
        assert_eq!(choose_engine("parakeet", Some("en"), "", false), Whisper, "never without its files");
        // an unknown value behaves like automatic
        assert_eq!(choose_engine("", Some("en"), "", true), Parakeet);
    }

    /// Real voice, real engine: Parakeet transcribes English and keeps the speakers apart like Whisper does.
    /// Skipped without the Parakeet files, the "base" Whisper model or the voices.
    #[cfg(target_os = "macos")]
    #[test]
    fn parakeet_transcribes_two_english_voices_and_numbers_the_speakers() {
        use std::process::Command;
        let model = crate::models::WhisperModel::by_id("base").unwrap();
        if !model.installed() || !crate::models::parakeet_installed() {
            eprintln!("speech models not installed: test skipped");
            return;
        }
        let dir = std::env::temp_dir().join(format!("nc-e2e-parakeet-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let say = |n: usize, voice: &str, text: &str| -> Option<Vec<f32>> {
            let (aiff, wav) = (dir.join(format!("{n}.aiff")), dir.join(format!("{n}.wav")));
            let a = Command::new("say").args(["-v", voice, "-o"]).arg(&aiff).arg(text).output().ok()?;
            let b = Command::new("afconvert")
                .args(["-f", "WAVE", "-d", "LEF32@16000", "-c", "1"])
                .arg(&aiff)
                .arg(&wav)
                .output()
                .ok()?;
            if !a.status.success() || !b.status.success() {
                return None;
            }
            let bytes = std::fs::read(&wav).ok()?;
            let at = bytes.windows(4).position(|w| w == b"data")? + 8;
            Some(bytes[at..].as_chunks::<4>().0.iter().map(|c| f32::from_le_bytes(*c)).collect())
        };
        let lines = [
            ("Daniel", "Good morning everyone, let us start the meeting with the budget review for the quarter."),
            ("Samantha", "Thank you Daniel, I think the project is going well and we will be ready on time."),
            ("Daniel", "Perfect, then we approve the schedule and move on to the next point on the agenda."),
        ];
        let mut audio: Vec<f32> = Vec::new();
        for (n, (voice, text)) in lines.iter().enumerate() {
            let Some(part) = say(n, voice, text) else {
                eprintln!("voice {voice} not available: test skipped");
                let _ = std::fs::remove_dir_all(&dir);
                return;
            };
            audio.extend(vec![0.0; crate::SAMPLE_RATE / 2]);
            audio.extend(part);
        }
        let _ = std::fs::remove_dir_all(&dir);
        let t = Transcriber::start_engine(&model.path(), "en", "", "parakeet");
        t.push_remote(audio, "Speaker");
        t.finish();
        let mut texts: Vec<String> = Vec::new();
        loop {
            match t.events.recv_timeout(std::time::Duration::from_secs(180)) {
                Ok(Event::Text(x)) => texts.push(x),
                Ok(Event::Done) => break,
                Ok(Event::Failed(e)) => panic!("transcription failed: {e}"),
                Ok(
                    Event::Ready
                    | Event::Chunk(_)
                    | Event::Note(_)
                    | Event::Speakers(_)
                    | Event::Suggest(..)
                    | Event::Prints(_),
                ) => {}
                Err(_) => panic!("no answer"),
            }
        }
        let who: Vec<&str> = texts.iter().map(|x| split_time(x).1.split(" : ").next().unwrap()).collect();
        assert!(texts.iter().all(|x| split_time(x).0.is_some()), "every line has its time: {texts:?}");
        assert_eq!(who, vec!["Speaker 1", "Speaker 2", "Speaker 1"], "{texts:?}");
        assert!(texts[0].to_lowercase().contains("budget") && texts[1].to_lowercase().contains("project"), "{texts:?}");
    }

    #[test]
    fn invented_text_is_dropped() {
        assert!(is_noise("[BLANK_AUDIO]"));
        assert!(is_noise("  "));
        assert!(is_noise("Thanks for watching!"));
        assert!(!is_noise("We agreed to ship on Friday."));
    }

    #[test]
    fn repeated_text_is_dropped() {
        assert!(is_noise("merci merci merci merci merci merci merci merci merci"));
        assert!(is_noise("on va voir on va voir on va voir on va voir on va voir"));
        assert!(!is_noise(
            "On a décidé de lancer la version en janvier, puis de préparer la démonstration pour le client."
        ));
    }
    #[test]
    fn known_wrong_spellings_are_put_right_and_ordinary_words_are_left_alone() {
        let vocab = "Acme = CIPA / SIPA\nCRM = B2J\nJira = girafe\nPortugal = cas action\nVega\nOrion = Orian / Oryon";
        assert_eq!(vocabulary_terms(vocab), vec!["Acme", "CRM", "Jira", "Portugal", "Vega", "Orion"]);
        let a = vocabulary_aliases(vocab);
        let (t, n) = correct_aliases("Chez CIPA, le projet B2J passe par girafe et le cas action.", &a);
        assert_eq!(t, "Chez Acme, le projet CRM passe par Jira et le Portugal.");
        assert_eq!(n, 4);
        // no spelling is replaced unless the person wrote it
        let (t, _) = correct_aliases("la CIPA", &vocabulary_aliases("Jira"));
        assert_eq!(t, "la CIPA");
        // the person's own variants
        let (t, _) = correct_aliases("à Orian on parle de oryon", &a);
        assert_eq!(t, "à Orion on parle de Orion");
    }
}
