//! What really happened in a meeting: the settings used, which engine and language wrote each piece of the
//! transcript, what was thrown away, how loud each track was, when the source changed, and who wrote the
//! notes. Kept on this Mac next to the meeting's audio, in `meetings/<id>/trace.json`, and shown by the
//! Diagnostic button of the meeting block.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Everything known about one meeting block: one entry per recording (a meeting can be resumed) and one
/// per set of notes written.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Trace {
    pub sessions: Vec<SessionTrace>,
    pub notes: Vec<NotesTrace>,
    /// New transcriptions of kept audio ("seconds" is the time they took).
    pub replays: Vec<SessionTrace>,
}

/// One recording, from Start to Stop.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SessionTrace {
    /// NøteCraft version.
    pub version: String,
    /// Local date and time of the start.
    pub started: String,
    pub seconds: u64,
    /// The settings at the start: source ("mic", "system", "both"), microphone, language ("auto", "fr"...),
    /// engine preference ("auto", "whisper", "parakeet") and speech model.
    pub source: String,
    pub device: String,
    pub language: String,
    pub engine: String,
    pub model: String,
    /// Number of words in the vocabulary.
    pub vocabulary: usize,
    pub chunks: Vec<ChunkTrace>,
    /// Changes during the recording, such as switching to the voices of the room.
    pub events: Vec<EventTrace>,
    /// Average level of each track, every ten seconds.
    pub levels: Vec<Levels>,
    /// Audio files kept for this recording (names in the meeting's folder).
    pub audio: Vec<String>,
}

impl SessionTrace {
    /// Whether both describe one recording: the same start and the same audio files.
    pub fn same_recording(&self, other: &SessionTrace) -> bool {
        self.started == other.started && self.audio == other.audio && !self.started.is_empty()
    }
}

/// One piece of audio handed to the speech engine.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ChunkTrace {
    /// Start in the recording and length, in seconds.
    pub at: f32,
    pub secs: f32,
    /// "mic", "system", "room" (the microphone, voices told apart) or "mixed".
    pub track: String,
    /// "whisper" or "parakeet"; empty when the piece was silent and skipped.
    pub engine: String,
    /// Language the text was written in ("fr", "en"...), or what auto detection gave; empty when unknown.
    pub language: String,
    /// Characters kept in the transcript.
    pub chars: usize,
    /// Pieces of text thrown away and why ("noise", "loop", "vocabulary").
    pub dropped: Vec<String>,
    /// Words of the vocabulary put right after the engine.
    pub corrected: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EventTrace {
    pub at: f32,
    pub what: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Levels {
    pub at: f32,
    pub mic: f32,
    pub system: f32,
}

/// One set of notes.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NotesTrace {
    pub started: String,
    /// "local" (a model on this Mac) or "cloud" (Claude, ChatGPT, Grok).
    pub mode: String,
    /// Engine and model, as shown in the app ("Claude (claude-sonnet-...)").
    pub engine: String,
    pub seconds: u64,
    /// Parts the transcript was read in (1 when read in one go).
    pub parts: usize,
    /// Names or figures of the notes that are not in the transcript, marked for checking.
    pub flagged: usize,
    /// Empty when the notes were written; the error otherwise.
    pub error: String,
}

/// Where the meetings' traces and audio are kept: next to the other app data, outside the notes folder,
/// so they never reach Git or a synced notes folder.
pub fn meetings_dir() -> PathBuf {
    crate::models::app_data().join("meetings")
}

/// The folder of one meeting. `key` is the block's id (letters and digits).
pub fn meeting_dir(key: &str) -> PathBuf {
    let safe: String = key.chars().filter(char::is_ascii_alphanumeric).collect();
    meetings_dir().join(if safe.is_empty() { "unknown".to_string() } else { safe })
}

impl Trace {
    pub fn load(key: &str) -> Option<Trace> {
        let text = std::fs::read_to_string(meeting_dir(key).join("trace.json")).ok()?;
        let mut t: Trace = serde_json::from_str(&text).ok()?;
        t.dedupe();
        Some(t)
    }

    /// Older versions saved the end of a recording twice: two sessions with the same start and the same audio
    /// files. Only the later (complete) one is kept, so the recordings are counted once.
    pub fn dedupe(&mut self) {
        let mut kept: Vec<SessionTrace> = Vec::with_capacity(self.sessions.len());
        for s in std::mem::take(&mut self.sessions) {
            match kept.last_mut() {
                Some(last) if last.same_recording(&s) => *last = s,
                _ => kept.push(s),
            }
        }
        self.sessions = kept;
    }

    /// Adds a recording's session, or replaces the one already saved for it (the same start and audio files).
    pub fn put_session(&mut self, session: SessionTrace) {
        match self.sessions.iter_mut().rev().find(|s| s.same_recording(&session)) {
            Some(old) => *old = session,
            None => self.sessions.push(session),
        }
    }

    pub fn save(&self, key: &str) -> std::io::Result<()> {
        let dir = meeting_dir(key);
        std::fs::create_dir_all(&dir)?;
        let text = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        // written aside and renamed, so a crash never leaves half a file
        let tmp = dir.join("trace.json.tmp");
        std::fs::write(&tmp, text)?;
        std::fs::rename(tmp, dir.join("trace.json"))
    }
}

impl SessionTrace {
    /// Pieces per engine, per language and thrown away, for the report.
    pub fn counts(&self) -> Counts {
        let mut c = Counts::default();
        for ch in &self.chunks {
            if ch.engine.is_empty() {
                c.silent += 1;
                continue;
            }
            bump(&mut c.engines, &ch.engine);
            if ch.chars > 0 {
                bump(&mut c.languages, if ch.language.is_empty() { "?" } else { &ch.language });
                bump(&mut c.tracks, &ch.track);
            }
            for d in &ch.dropped {
                bump(&mut c.dropped, d);
            }
            c.corrected += ch.corrected;
        }
        c
    }
}

/// Tallies of a recording, in order of first appearance.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Counts {
    pub engines: Vec<(String, usize)>,
    pub languages: Vec<(String, usize)>,
    pub tracks: Vec<(String, usize)>,
    pub dropped: Vec<(String, usize)>,
    pub silent: usize,
    pub corrected: usize,
}

fn bump(v: &mut Vec<(String, usize)>, key: &str) {
    match v.iter_mut().find(|(k, _)| k == key) {
        Some((_, n)) => *n += 1,
        None => v.push((key.to_string(), 1)),
    }
}

fn list(v: &[(String, usize)]) -> String {
    if v.is_empty() {
        return "-".into();
    }
    v.iter().map(|(k, n)| format!("{k} {n}")).collect::<Vec<_>>().join(", ")
}

fn mmss(secs: f32) -> String {
    let s = secs.max(0.0) as u64;
    format!("{:02}:{:02}", s / 60, s % 60)
}

/// The trace as plain text for the Diagnostic window, in French when `fr`.
pub fn report(t: &Trace, fr: bool) -> String {
    let l = |en: &'static str, f: &'static str| if fr { f } else { en };
    let mut out = String::new();
    if t.sessions.is_empty() && t.notes.is_empty() && t.replays.is_empty() {
        return l("Nothing recorded for this meeting yet.", "Rien d'enregistré pour cette réunion.").into();
    }
    for (i, s) in t.sessions.iter().enumerate() {
        let c = s.counts();
        out.push_str(&format!(
            "{} {} · {} · {} {}\n",
            l("Recording", "Enregistrement"),
            i + 1,
            s.started,
            mmss(s.seconds as f32),
            l("min", "min")
        ));
        out.push_str(&format!("  NøteCraft {}\n", s.version));
        out.push_str(&format!(
            "  {}: {} · {}: {}\n",
            l("Source", "Source"),
            s.source,
            l("microphone", "micro"),
            if s.device.is_empty() { "-" } else { &s.device }
        ));
        out.push_str(&format!(
            "  {}: {} · {}: {} · {}: {} · {}: {}\n",
            l("Language setting", "Langue réglée"),
            s.language,
            l("engine setting", "moteur réglé"),
            s.engine,
            l("model", "modèle"),
            s.model,
            l("vocabulary", "vocabulaire"),
            s.vocabulary
        ));
        out.push_str(&format!(
            "  {}: {} · {}: {}\n",
            l("Pieces by engine", "Morceaux par moteur"),
            list(&c.engines),
            l("silent", "silencieux"),
            c.silent
        ));
        out.push_str(&format!("  {}: {}\n", l("Languages written", "Langues écrites"), list(&c.languages)));
        out.push_str(&format!("  {}: {}\n", l("Tracks", "Pistes"), list(&c.tracks)));
        out.push_str(&format!("  {}: {}\n", l("Text thrown away", "Texte écarté"), list(&c.dropped)));
        out.push_str(&format!("  {}: {}\n", l("Vocabulary put right", "Vocabulaire corrigé"), c.corrected));
        if !s.events.is_empty() {
            out.push_str(&format!("  {}:\n", l("Changes", "Changements")));
            for e in &s.events {
                out.push_str(&format!("    [{}] {}\n", mmss(e.at), e.what));
            }
        }
        if !s.levels.is_empty() {
            let avg = |f: fn(&Levels) -> f32| s.levels.iter().map(f).sum::<f32>() / s.levels.len() as f32;
            let quiet_sys = s.levels.iter().filter(|x| x.system < 0.002).count();
            out.push_str(&format!(
                "  {}: {} {:.4} · {} {:.4} · {} {}/{}\n",
                l("Average level", "Niveau moyen"),
                l("mic", "micro"),
                avg(|x| x.mic),
                l("system", "système"),
                avg(|x| x.system),
                l("silent system windows", "fenêtres système muettes"),
                quiet_sys,
                s.levels.len()
            ));
        }
        out.push_str(&format!(
            "  {}: {}\n",
            l("Audio kept", "Audio conservé"),
            if s.audio.is_empty() { "-".to_string() } else { s.audio.join(", ") }
        ));
        out.push_str(&format!("  {}:\n", l("Pieces", "Morceaux")));
        for ch in &s.chunks {
            out.push_str(&format!(
                "    [{}] {:>4.1}s {:<7} {:<9} {:<3} {:>5} {}{}\n",
                mmss(ch.at),
                ch.secs,
                ch.track,
                if ch.engine.is_empty() { "-" } else { &ch.engine },
                if ch.language.is_empty() { "-" } else { &ch.language },
                ch.chars,
                l("chars", "car."),
                if ch.dropped.is_empty() {
                    String::new()
                } else {
                    format!(" · {} {}", l("dropped", "écarté"), ch.dropped.join(", "))
                }
            ));
        }
        out.push('\n');
    }
    for (i, r) in t.replays.iter().enumerate() {
        out.push_str(&format!(
            "{} {} · {} · {} {} · {} {} · {} {} · {} {} s\n",
            l("New transcription", "Retranscription"),
            i + 1,
            r.started,
            l("engine", "moteur"),
            r.engine,
            l("language", "langue"),
            r.language,
            l("model", "modèle"),
            r.model,
            l("took", "durée"),
            r.seconds
        ));
    }
    for n in &t.notes {
        out.push_str(&format!(
            "{} · {} · {} ({}) · {} s · {} {} · {} {}\n",
            l("Notes", "Compte rendu"),
            n.started,
            n.engine,
            n.mode,
            n.seconds,
            n.parts,
            l("parts", "parties"),
            n.flagged,
            l("flagged", "signalés")
        ));
        if !n.error.is_empty() {
            out.push_str(&format!("  {}: {}\n", l("Error", "Erreur"), n.error));
        }
    }
    out
}

/// Signs of quality that need no reference text: what a person would check by reading the transcript.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Metrics {
    /// Seconds of audio that held sound (pieces not skipped as silent), when known.
    pub speech_secs: f32,
    pub words: usize,
    /// Words per minute of sound: people say 120 to 160; far less means speech was missed.
    pub words_per_min: f32,
    /// Pieces written in each language, and how often it changed from one piece to the next.
    pub languages: Vec<(String, usize)>,
    pub switches: usize,
    /// Pieces of text thrown away (noise, loops, vocabulary echoes).
    pub dropped: usize,
    /// Share of word triples seen before: high when the engine repeats itself.
    pub repeated: f32,
    /// Words of the vocabulary found in the text, out of all of them.
    pub vocabulary_found: usize,
    pub vocabulary_total: usize,
    /// Different speaker names in the text.
    pub speakers: usize,
}

/// Measures a transcript (`lines` as written in the page, "[mm:ss] Name : text") and the pieces that
/// wrote it (empty for meetings recorded before traces were kept).
pub fn metrics(lines: &[String], chunks: &[ChunkTrace], vocabulary: &str) -> Metrics {
    let mut m = Metrics::default();
    let mut speakers: Vec<&str> = Vec::new();
    let mut words: Vec<String> = Vec::new();
    for line in lines {
        let body = crate::transcribe::split_time(line).1;
        let text = match body.split_once(" : ") {
            Some((who, rest)) if who.chars().count() <= 40 => {
                if !speakers.contains(&who) {
                    speakers.push(who);
                }
                rest
            }
            _ => body,
        };
        words.extend(
            text.split(|c: char| !c.is_alphanumeric() && c != '\'' && c != '-')
                .filter(|w| !w.is_empty())
                .map(str::to_lowercase),
        );
    }
    m.words = words.len();
    m.speakers = speakers.len();
    let triples: Vec<_> = words.windows(3).collect();
    if !triples.is_empty() {
        let unique: std::collections::HashSet<_> = triples.iter().collect();
        m.repeated = 1.0 - unique.len() as f32 / triples.len() as f32;
    }
    let mut last: Option<&str> = None;
    for c in chunks {
        if !c.engine.is_empty() {
            m.speech_secs += c.secs;
        }
        m.dropped += c.dropped.len();
        if c.chars > 0 && !c.language.is_empty() {
            bump(&mut m.languages, &c.language);
            if last.is_some_and(|l| l != c.language) {
                m.switches += 1;
            }
            last = Some(&c.language);
        }
    }
    if m.speech_secs > 0.0 {
        m.words_per_min = m.words as f32 / (m.speech_secs / 60.0);
    }
    let text = words.join(" ");
    let terms = crate::transcribe::vocabulary_terms(vocabulary);
    m.vocabulary_total = terms.len();
    m.vocabulary_found = terms.iter().filter(|t| text.contains(&t.to_lowercase())).count();
    m
}

/// Two transcripts side by side, as plain text: before (what was written live) and after.
pub fn compare(before: &Metrics, after: &Metrics, fr: bool) -> String {
    let l = |en: &'static str, f: &'static str| if fr { f } else { en };
    let wpm = |m: &Metrics| if m.speech_secs > 0.0 { format!("{:.0}", m.words_per_min) } else { "-".into() };
    let rows: Vec<(&str, String, String)> = vec![
        (l("Words", "Mots"), before.words.to_string(), after.words.to_string()),
        (l("Words per minute of sound", "Mots par minute de son"), wpm(before), wpm(after)),
        (l("Languages", "Langues"), list(&before.languages), list(&after.languages)),
        (l("Language changes", "Changements de langue"), before.switches.to_string(), after.switches.to_string()),
        (l("Text thrown away", "Texte écarté"), before.dropped.to_string(), after.dropped.to_string()),
        (
            l("Repeated words", "Mots répétés"),
            format!("{:.0} %", before.repeated * 100.0),
            format!("{:.0} %", after.repeated * 100.0),
        ),
        (
            l("Vocabulary found", "Vocabulaire retrouvé"),
            format!("{}/{}", before.vocabulary_found, before.vocabulary_total),
            format!("{}/{}", after.vocabulary_found, after.vocabulary_total),
        ),
        (l("Speakers", "Intervenants"), before.speakers.to_string(), after.speakers.to_string()),
    ];
    let mut out = format!("{:<28} {:<22} {}\n", "", l("Before", "Avant"), l("After", "Après"));
    for (k, a, b) in rows {
        out.push_str(&format!("{k:<28} {a:<22} {b}\n"));
    }
    out
}

/// Deletes the audio of meetings recorded more than `days` days ago; the traces stay.
pub fn prune_audio(days: u64) {
    let Ok(dirs) = std::fs::read_dir(meetings_dir()) else { return };
    let limit = std::time::Duration::from_secs(days * 86_400);
    for d in dirs.flatten() {
        let Ok(files) = std::fs::read_dir(d.path()) else { continue };
        for f in files.flatten() {
            let p = f.path();
            let old =
                f.metadata().and_then(|m| m.modified()).ok().and_then(|m| m.elapsed().ok()).is_some_and(|e| e > limit);
            if old && p.extension().is_some_and(|x| x == "wav") {
                let _ = std::fs::remove_file(p);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_recording_saved_twice_is_counted_once() {
        let a =
            SessionTrace { started: "18 Dec 2026 10:00".into(), audio: vec!["1-mic.wav".into()], ..Default::default() };
        let b = SessionTrace { seconds: 55, chunks: vec![ChunkTrace::default()], ..a.clone() };
        let other =
            SessionTrace { started: "18 Dec 2026 11:00".into(), audio: vec!["2-mic.wav".into()], ..Default::default() };
        let mut t = Trace { sessions: vec![a.clone(), b.clone(), other.clone()], ..Default::default() };
        t.dedupe();
        assert_eq!(t.sessions, vec![b.clone(), other]);
        // saving it again updates it instead of adding a second one
        let mut t = Trace::default();
        t.put_session(a);
        t.put_session(b.clone());
        assert_eq!(t.sessions, vec![b]);
    }

    use super::*;

    fn sample() -> Trace {
        let chunk = |at: f32, engine: &str, lang: &str, chars: usize, dropped: &[&str]| ChunkTrace {
            at,
            secs: 10.0,
            track: "mic".into(),
            engine: engine.into(),
            language: lang.into(),
            chars,
            dropped: dropped.iter().map(|d| d.to_string()).collect(),
            corrected: 0,
        };
        Trace {
            sessions: vec![SessionTrace {
                version: "0.8.0".into(),
                started: "08 Dec 2026 14:00".into(),
                seconds: 1380,
                source: "both".into(),
                language: "auto".into(),
                engine: "auto".into(),
                model: "large-v3".into(),
                chunks: vec![
                    chunk(0.0, "whisper", "en", 9, &[]),
                    chunk(10.0, "whisper", "ko", 12, &[]),
                    chunk(20.0, "", "", 0, &[]),
                    chunk(30.0, "whisper", "fr", 80, &["noise"]),
                ],
                events: vec![EventTrace { at: 31.0, what: "room voices".into() }],
                levels: vec![Levels { at: 0.0, mic: 0.02, system: 0.0 }, Levels { at: 10.0, mic: 0.04, system: 0.003 }],
                ..Default::default()
            }],
            notes: vec![NotesTrace {
                mode: "local".into(),
                engine: "Ollama (qwen3.5:9b)".into(),
                parts: 4,
                ..Default::default()
            }],
            replays: Vec::new(),
        }
    }

    #[test]
    fn the_counts_show_engines_languages_and_what_was_thrown_away() {
        let c = sample().sessions[0].counts();
        assert_eq!(c.engines, vec![("whisper".to_string(), 3)]);
        assert_eq!(c.languages.iter().map(|x| x.0.as_str()).collect::<Vec<_>>(), ["en", "ko", "fr"]);
        assert_eq!((c.silent, c.dropped.clone()), (1, vec![("noise".to_string(), 1)]));
    }

    #[test]
    fn the_report_reads_in_both_languages_and_lists_every_piece() {
        let fr = report(&sample(), true);
        assert!(fr.contains("Langues écrites: en 1, ko 1, fr 1"), "{fr}");
        assert!(fr.contains("[00:31] room voices") && fr.contains("Compte rendu"), "{fr}");
        assert!(fr.contains("fenêtres système muettes 1/2"), "{fr}");
        let en = report(&sample(), false);
        assert!(en.contains("Pieces by engine: whisper 3") && en.contains("dropped noise"), "{en}");
        assert!(report(&Trace::default(), false).starts_with("Nothing"));
    }

    #[test]
    fn an_old_or_partial_trace_still_loads() {
        let t: Trace = serde_json::from_str(r#"{"sessions":[{"model":"small"}]}"#).unwrap();
        assert_eq!(t.sessions[0].model, "small");
        assert!(t.notes.is_empty());
        let back: Trace = serde_json::from_str(&serde_json::to_string(&sample()).unwrap()).unwrap();
        assert_eq!(back, sample());
    }

    #[test]
    fn the_metrics_read_the_transcript_without_a_reference() {
        let lines: Vec<String> = [
            "[00:00] Me : bonjour à tous, on parle du budget Contoso",
            "[00:10] Speaker 1 : oui le budget le budget le budget le budget",
            "plain line without speaker",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let s = &sample().sessions[0];
        let m = metrics(&lines, &s.chunks, "Contoso, Lyon");
        assert_eq!(m.speakers, 2);
        assert_eq!((m.vocabulary_found, m.vocabulary_total), (1, 2));
        assert_eq!(m.switches, 2); // en, ko, fr
        assert_eq!(m.speech_secs, 30.0);
        assert!(m.repeated > 0.2, "{m:?}");
        assert!((m.words_per_min - m.words as f32 * 2.0).abs() < 0.01);
        let table = compare(&Metrics::default(), &m, true);
        assert!(table.contains("Avant") && table.contains("Vocabulaire retrouvé") && table.contains("1/2"), "{table}");
    }

    #[test]
    fn a_meeting_folder_name_is_only_letters_and_digits() {
        assert!(meeting_dir("ab/../c").ends_with("meetings/abc"));
        assert!(meeting_dir("").ends_with("meetings/unknown"));
    }
}
