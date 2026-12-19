//! Meeting notes for long transcripts.
//!
//! A small local model cannot read an hour of conversation in one go: it keeps the start and the end
//! and invents the rest. So the transcript is read part by part, each part gives a short list of
//! facts, decisions, actions and open questions, and the notes are written from those lists. Nothing
//! the model says is trusted blindly: numbers and names are checked against the transcript.
//!
//! The model is passed in as a closure, so the whole thing is testable without a model.

use crate::prompts::{Prompt, FORMAT};
use crate::AiError;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicUsize, Ordering};

mod verify;
pub use verify::{dedupe_sections, flag_ungrounded, normalise_actions};

/// Below this size the transcript is read in one go: parts would only lose context.
pub const SINGLE_PASS_CHARS: usize = 12_000;
/// What the app lets a local model read in one go: about 75 minutes of speech, which fits the 32k tokens that are
/// asked of Ollama. Notes written from summaries of summaries mix up who does what.
pub const LOCAL_SINGLE_PASS_CHARS: usize = 70_000;
/// A cloud model (Claude, ChatGPT, Grok) reads up to this much in one go (about 100,000 tokens).
pub const CLOUD_SINGLE_PASS_CHARS: usize = 350_000;
/// Size of one part (characters, about 2,500 tokens).
pub const PART_CHARS: usize = 7_000;
/// How much of the previous part is repeated at the start of the next one.
pub const PART_OVERLAP: usize = 600;
/// More extracts than this are thinned out before writing (characters).
pub const EXTRACT_BUDGET: usize = 24_000;
/// At most this many open questions reach the notes.
pub const MAX_QUESTIONS: usize = 10;
/// Parts read together when the facts of the meeting are summed up stretch by stretch (about 12 minutes).
pub const BLOCK_PARTS: usize = 2;
/// A part longer than this that yields nothing is asked about again.
const EMPTY_PART_CHARS: usize = 2_000;

/// Where the work stands, for the progress display.
#[derive(Default)]
pub struct Progress {
    pub step: AtomicUsize,
    pub total: AtomicUsize,
}

impl Progress {
    fn set_total(&self, n: usize) {
        self.total.store(n, Ordering::Relaxed);
    }
    fn advance(&self) {
        self.step.fetch_add(1, Ordering::Relaxed);
    }
    /// "3/9" once the number of steps is known.
    pub fn label(&self) -> Option<String> {
        let t = self.total.load(Ordering::Relaxed);
        (t > 0).then(|| format!("{}/{}", self.step.load(Ordering::Relaxed).min(t), t))
    }
}

#[derive(Clone, Copy)]
pub struct NotesRequest<'a> {
    /// The template text: what the notes must contain.
    pub structure: &'a str,
    pub title: &'a str,
    /// The meeting's date, or a sentence saying it is unknown.
    pub date: &'a str,
    pub transcript: &'a str,
    /// What the page says above the meeting (agenda, attendees...). May be empty.
    pub page_notes: &'a str,
    /// The user's own vocabulary (names, projects, jargon), as typed in the settings. May be empty.
    pub vocabulary: &'a str,
    /// The "Voix : Speaker 2 = Marc ; ..." line of the previous notes, possibly corrected by the person.
    /// When it holds voices, the model is not asked who is who again. May be empty.
    pub voices: &'a str,
    /// Keep the summary of every stretch of a long meeting, in a toggle under the notes.
    pub detailed: bool,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct NotesOutput {
    pub markdown: String,
    /// Lines marked "(?)" because a number or a name is not in the transcript.
    pub flagged: usize,
    /// Parts read (1 when the transcript was short).
    pub parts: usize,
    /// What may have gone missing: a part that gave nothing, extracts left out, a prompt that filled the
    /// model's context window. Empty when everything was read and kept.
    pub warnings: Vec<String>,
    /// Who each "Speaker N" was taken for, as the editable "Voix : ..." line (empty when nobody was named).
    pub voices: String,
    /// Words that the speech recognition probably got wrong, listed in the note at the top of the notes.
    pub suspects: Vec<String>,
}

type Llm<'a> = &'a dyn Fn(&Prompt) -> Result<String, AiError>;

/// Writes the notes. See the module documentation.
pub fn write_notes(llm: Llm, req: &NotesRequest, progress: &Progress) -> Result<NotesOutput, AiError> {
    write_notes_with(llm, req, progress, SINGLE_PASS_CHARS)
}

/// Like `write_notes`, reading the transcript in one go up to `single_pass` characters: `SINGLE_PASS_CHARS`
/// for a local model, `CLOUD_SINGLE_PASS_CHARS` for a cloud one. The same checks run on the result
/// whatever the model: names and numbers not in the transcript, and times that do not exist.
pub fn write_notes_with(
    llm: Llm,
    req: &NotesRequest,
    progress: &Progress,
    single_pass: usize,
) -> Result<NotesOutput, AiError> {
    let wants_times = structure_wants_times(req.structure);
    let sections = template_sections(req.structure);
    let mut warnings: Vec<String> = Vec::new();
    // with NOTECRAFT_DEBUG_NOTES set, every prompt is printed as it is sent (system, then user)
    let inner = llm;
    let llm = |p: &Prompt| -> Result<String, AiError> {
        if debug_notes() {
            eprintln!("--- prompt: system ---\n{}\n--- prompt: user ---\n{}\n--- end of prompt ---", p.system, p.user);
        }
        inner(p)
    };
    // who is each "Speaker N": the line the person corrected, else the model's answer; low confidence stays "(?)"
    let participants = participants_in(req.page_notes);
    let mut voices: Vec<Voice> = Vec::new();
    if !participants.is_empty() && has_generic_voices(req.transcript) {
        voices = parse_voices(req.voices, &participants);
        if voices.is_empty() {
            match identify_speakers(&llm, req.transcript, &participants) {
                Ok(v) => voices = v,
                Err(e) => warnings.push(format!("the voices could not be matched to the participants: {e}")),
            }
        }
    }
    // a voice that is only a guess stays "Speaker N" in the transcript the model reads
    let named_transcript = apply_voices(req.transcript, &voices);
    let voices_text = voices_line(&voices);
    let req = &NotesRequest { transcript: &named_transcript, ..*req };
    // noise voices lose their label and the names called out in the meeting replace "Speaker N"
    let tidy = tidy_speakers(req.transcript, req.vocabulary);
    let segments = clean_segments(&tidy);
    let cleaned = segments.join("\n");
    let speakers = speaker_names(&segments);
    let finish = |md: String| -> String {
        let md = clean_participants(&drop_echoed_sections(&md, req.structure), &speakers, req.page_notes);
        let md = tidy_lists(&list_the_invited(&md, &participants));
        // checks made by code: one shape for the actions, owners only when named, a fact in one section
        let md = dedupe_sections(&normalise_actions(&md, req.transcript));
        if wants_times {
            // the times are the transcript's, not the model's: each one is looked up again from the words of its line
            ground_owners(&fix_times(&md, &tidy), &tidy)
        } else {
            strip_times(&md)
        }
    };

    let size = cleaned.chars().count();
    let mut whole = None;
    if size <= single_pass {
        progress.set_total(1);
        match llm(&single_pass_prompt(req, &cleaned, &speakers)) {
            Ok(answer) => whole = Some(answer),
            // a Mac short on memory or a slow model: a long meeting can still be read part by part
            Err(e) if size > SINGLE_PASS_CHARS && single_pass <= LOCAL_SINGLE_PASS_CHARS => {
                warnings.push(format!("the meeting could not be read in one go ({e}): read part by part"));
            }
            Err(e) => return Err(e),
        }
    }
    if let Some(answer) = whole {
        let md = finish(crate::clean_answer(&answer));
        warnings.extend(crate::take_warnings());
        progress.advance();
        let (markdown, flagged) = flag_unsupported(&md, req.transcript, &allowed_text(req));
        let (markdown, wrong_times) = flag_times(&markdown, req.transcript);
        let (markdown, ungrounded) = flag_ungrounded(&markdown, req.transcript);
        warnings.truncate(20);
        return Ok(NotesOutput {
            markdown,
            flagged: flagged + wrong_times + ungrounded,
            parts: 1,
            warnings,
            voices: voices_text,
            ..Default::default()
        });
    }

    let parts = split_parts(&segments, PART_CHARS, PART_OVERLAP);
    let blocks = parts.len().div_ceil(BLOCK_PARTS);
    // context sheet + one extraction per part + one summary per stretch + the final writing
    progress.set_total(parts.len() + blocks + 2);

    let glossary = all_glossary(req);
    // while the parts are read, nothing is known yet of what the meeting is about: a subject guessed from its
    // first and last minutes would make the model drop what was said in between
    let reading = format!("Meeting: {}\nDate: {}", req.title, req.date);
    let mut extracts = Vec::new();
    for (i, part) in parts.iter().enumerate() {
        let raw = llm(&extract_prompt(&reading, &glossary, &sections, part, i + 1, parts.len(), false))?;
        let mut found = parse_extracts(&raw, part);
        found.iter_mut().for_each(|e| e.part = i);
        // a long part cannot hold nothing: ask again, more firmly
        if found.is_empty() && part.chars().count() > EMPTY_PART_CHARS {
            let raw = llm(&extract_prompt(&reading, &glossary, &sections, part, i + 1, parts.len(), true))?;
            found = parse_extracts(&raw, part);
            found.iter_mut().for_each(|e| e.part = i);
            if found.is_empty() {
                warnings.push(format!(
                    "part {} of {} ({} characters) gave nothing, even when asked again: that stretch of the meeting is missing from the notes",
                    i + 1,
                    parts.len(),
                    part.chars().count()
                ));
            }
        }
        if debug_notes() {
            eprintln!(
                "--- part {} answer ---\n{raw}\n--- kept {} of it ---\n{}",
                i + 1,
                found.len(),
                render_extracts(&found)
            );
        }
        extracts.extend(found);
        progress.advance();
    }
    warnings.extend(crate::take_warnings());
    let extracts = dedupe(extracts);
    let before_thinning = extracts.len();
    let extracts = thin(extracts, EXTRACT_BUDGET);
    if extracts.len() < before_thinning {
        warnings.push(format!(
            "{} of {} extracts were left out to stay within the {EXTRACT_BUDGET} character budget of the final step",
            before_thinning - extracts.len(),
            before_thinning
        ));
    }
    // the subject of the meeting, from what was found in every part of it
    let context = clean_answer_text(&llm(&context_prompt(req, &extracts, parts.len(), &speakers))?);
    progress.advance();
    if debug_notes() {
        eprintln!("--- briefing ---\n{context}\n--- extracts for the writing ---\n{}", render_extracts(&extracts));
    }

    // the facts, stretch by stretch of about twelve minutes, so that every part of the meeting weighs its share
    let mut stretches: Vec<(String, String)> = Vec::new();
    let mut titles: Vec<String> = Vec::new();
    let french = looks_french(req.structure);
    for b in 0..blocks {
        let first = b * BLOCK_PARTS;
        let last = ((b + 1) * BLOCK_PARTS).min(parts.len()) - 1;
        let facts: Vec<Extract> =
            extracts.iter().filter(|e| e.kind == Kind::Fact && e.part >= first && e.part <= last).cloned().collect();
        if !facts.is_empty() {
            let label = stretch_label(&parts[first..=last], b + 1, blocks);
            let answer = llm(&block_prompt(&context, &glossary, &label, &facts, req.structure, req.transcript))
                .map(|a| crate::clean_answer(&a));
            let text = match answer {
                Ok(t) if t.lines().filter(|l| l.trim_start().starts_with('-')).count() >= 1 => t,
                _ => {
                    warnings.push(format!(
                        "stretch {label} could not be summed up: its raw facts were given to the writing step"
                    ));
                    facts.iter().map(|e| format!("- {}", e.text)).collect::<Vec<_>>().join("\n")
                }
            };
            titles.push(stretch_title(&label, b + 1, blocks, french, wants_times));
            stretches.push((label, text));
        }
        progress.advance();
    }
    warnings.extend(crate::take_warnings());

    let mut md = finish(crate::clean_answer(&llm(&write_prompt(req, &context, &speakers, &extracts, &stretches, ""))?));
    // every stretch must leave a trace in the notes: when one does not, the writing is asked again once
    let missing = uncovered_stretches(&md, &stretches);
    if !missing.is_empty() {
        let labels: Vec<&str> = missing.iter().map(|&i| stretches[i].0.as_str()).collect();
        warnings.push(format!(
            "the notes did not cover {}: written again with those stretches pointed out",
            labels.join(", ")
        ));
        let todo: String =
            missing.iter().map(|&i| format!("Stretch {}:\n{}\n", stretches[i].0, stretches[i].1.trim())).collect();
        let again =
            finish(crate::clean_answer(&llm(&write_prompt(req, &context, &speakers, &extracts, &stretches, &todo))?));
        if uncovered_stretches(&again, &stretches).len() <= missing.len() {
            md = again;
        }
        let still = uncovered_stretches(&md, &stretches);
        if !still.is_empty() {
            let labels: Vec<&str> = still.iter().map(|&i| stretches[i].0.as_str()).collect();
            warnings.push(format!("the notes still do not cover {}", labels.join(", ")));
        }
    }
    warnings.extend(crate::take_warnings());
    progress.advance();
    let (markdown, flagged) = flag_unsupported(&md, req.transcript, &allowed_text(req));
    let (markdown, wrong_times) = flag_times(&markdown, req.transcript);
    let (markdown, ungrounded) = flag_ungrounded(&markdown, req.transcript);
    // whatever the model left out of its own summary is still here: the summary of every stretch, as written
    let markdown = if req.detailed { with_detailed_notes(&markdown, &stretches, &titles, french) } else { markdown };
    warnings.truncate(20);
    Ok(NotesOutput {
        markdown,
        flagged: flagged + wrong_times + ungrounded,
        parts: parts.len(),
        warnings,
        voices: voices_text,
        ..Default::default()
    })
}

/// Set NOTECRAFT_DEBUG_NOTES to print what the model answered at each step (to stderr).
fn debug_notes() -> bool {
    std::env::var_os("NOTECRAFT_DEBUG_NOTES").is_some()
}

/// The template's spellings and the user's vocabulary, as one block every step sees.
fn all_glossary(req: &NotesRequest) -> String {
    let mut g = glossary_lines(req.structure);
    let v = req.vocabulary.trim();
    if !v.is_empty() {
        if !g.is_empty() {
            g.push('\n');
        }
        g.push_str("Names and terms spelled this way: ");
        g.push_str(
            &v.split(['\n', ','])
                .map(|t| t.split('=').next().unwrap_or("").trim())
                .filter(|t| !t.is_empty())
                .collect::<Vec<_>>()
                .join(", "),
        );
    }
    g
}

/// Lines of the template that give preferred spellings (a glossary, known recognition errors): every step sees them.
pub fn glossary_lines(structure: &str) -> String {
    structure
        .lines()
        .map(|l| l.trim().trim_start_matches(['-', '*', ' ']).trim().to_string())
        .filter(|l| {
            let f = fold(l);
            [
                "glossary",
                "glossaire",
                "vocabulary",
                "vocabulaire",
                "known recognition",
                "known errors",
                "erreurs connues",
            ]
            .iter()
            .any(|k| f.starts_with(k))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn glossary_block(g: &str) -> String {
    if g.trim().is_empty() {
        String::new()
    } else {
        format!(
            "\nSpellings to prefer when a heard word is close (the transcript is automatic recognition):\n{}\n",
            g.trim()
        )
    }
}

fn clean_answer_text(s: &str) -> String {
    crate::clean_answer(s)
}

/// Text whose words are always allowed in the notes: the template (it may hold a glossary), the title, the date.
fn allowed_text(req: &NotesRequest) -> String {
    format!("{} {} {} {} {}", req.structure, req.title, req.date, req.page_notes, req.vocabulary)
}

// ---------------------------------------------------------------------------------------------
// Reading the transcript

const FILLERS: &[&str] = &[
    "mm", "mmm", "mhm", "hmm", "hum", "euh", "heu", "uh", "um", "ah", "oh", "ok", "okay", "ouais", "yeah", "yep",
    "bon", "hein",
];

/// "[12:31] Name : text" into (Some("[12:31]"), "Name : text"). A line without a time comes back whole.
pub fn split_time(line: &str) -> (Option<&str>, &str) {
    let t = line.trim_start();
    if t.starts_with('[') {
        if let Some(end) = t.find(']') {
            let inner = &t[1..end];
            let parts: Vec<&str> = inner.split(':').collect();
            let digits = |p: &&str| !p.is_empty() && p.len() <= 2 && p.chars().all(|c| c.is_ascii_digit());
            if (parts.len() == 2 || parts.len() == 3) && parts.iter().all(digits) {
                return (Some(&t[..=end]), t[end + 1..].trim_start());
            }
        }
    }
    (None, line)
}

/// "Name : text" into (Some(name), text). A time in front of the line is ignored.
pub fn split_speaker(line: &str) -> (Option<&str>, &str) {
    let line = split_time(line).1;
    if let Some((a, b)) = line.split_once(" : ") {
        let a = a.trim();
        if !a.is_empty() && a.chars().count() <= 40 && !a.contains(['.', '?', '!', '<', '>']) {
            return (Some(a), b.trim());
        }
    }
    (None, line.trim())
}

fn is_filler(text: &str) -> bool {
    let words: Vec<String> = text
        .split_whitespace()
        .map(|w| w.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase())
        .filter(|w| !w.is_empty())
        .collect();
    words.is_empty() || (words.len() <= 3 && words.iter().all(|w| FILLERS.contains(&w.as_str())))
}

/// Longest turn kept as one entry (characters): longer text is cut at a sentence end.
const TURN_CHARS: usize = 900;

/// Cuts a long text into pieces of at most `max` characters, at the end of a sentence when possible.
fn split_long(text: &str, max: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for word in text.split_whitespace() {
        let sentence_end = cur.ends_with(['.', '?', '!']);
        if !cur.is_empty()
            && (cur.chars().count() + word.chars().count() + 1 > max
                || (sentence_end && cur.chars().count() > max * 2 / 3))
        {
            out.push(std::mem::take(&mut cur));
        }
        if !cur.is_empty() {
            cur.push(' ');
        }
        cur.push_str(word);
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// The transcript as one entry per turn: noise removed, short consecutive lines of one speaker joined,
/// long ones cut. When every line has the same label (a single microphone) the turns stay small anyway.
pub fn clean_segments(transcript: &str) -> Vec<String> {
    let mut out: Vec<(Option<String>, Option<String>, String)> = Vec::new();
    for line in transcript.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let (time, _) = split_time(line);
        let (who, text) = split_speaker(line);
        if is_filler(text) {
            continue;
        }
        match out.last_mut() {
            Some((prev, _, body))
                if prev.as_deref() == who
                    && who.is_some()
                    && body.chars().count() + text.chars().count() < TURN_CHARS =>
            {
                body.push(' ');
                body.push_str(text);
            }
            _ => out.push((who.map(str::to_string), time.map(str::to_string), text.to_string())),
        }
    }
    let mut res = Vec::new();
    for (who, time, text) in out {
        for piece in split_long(&text, TURN_CHARS) {
            let line = match &who {
                Some(w) => format!("{w} : {piece}"),
                None => piece,
            };
            res.push(match &time {
                Some(t) => format!("{t} {line}"),
                None => line,
            });
        }
    }
    res
}

/// Real names used as speaker labels, most frequent first. "Me", "Speaker 3" and the like are not names.
pub fn speaker_names(segments: &[String]) -> Vec<String> {
    let mut counts: Vec<(String, usize)> = Vec::new();
    for s in segments {
        if let (Some(w), _) = split_speaker(s) {
            if is_generic_speaker(w) {
                continue;
            }
            match counts.iter_mut().find(|(n, _)| n == w) {
                Some((_, c)) => *c += 1,
                None => counts.push((w.to_string(), 1)),
            }
        }
    }
    counts.sort_by_key(|a| std::cmp::Reverse(a.1));
    counts.into_iter().map(|(n, _)| n).collect()
}

fn is_generic_speaker(name: &str) -> bool {
    let l = name.to_lowercase();
    let l = l.trim();
    matches!(l, "me" | "moi" | "others" | "autres" | "unknown" | "inconnu")
        || l.strip_prefix("speaker")
            .or_else(|| l.strip_prefix("intervenant"))
            .is_some_and(|r| r.trim().chars().all(|c| c.is_ascii_digit()))
}

/// Cuts the turns into parts of about `target` characters, each starting with the end of the previous one.
pub fn split_parts(segments: &[String], target: usize, overlap: usize) -> Vec<String> {
    let mut parts: Vec<String> = Vec::new();
    let mut cur: Vec<&str> = Vec::new();
    let mut len = 0usize;
    for s in segments {
        let n = s.chars().count() + 1;
        if len + n > target && !cur.is_empty() {
            parts.push(cur.join("\n"));
            // carry over the last turns, up to `overlap` characters
            let mut keep: Vec<&str> = Vec::new();
            let mut kept = 0;
            for prev in cur.iter().rev() {
                let m = prev.chars().count() + 1;
                if kept + m > overlap {
                    break;
                }
                keep.push(prev);
                kept += m;
            }
            keep.reverse();
            len = kept;
            cur = keep;
        }
        cur.push(s);
        len += n;
    }
    if !cur.is_empty() {
        parts.push(cur.join("\n"));
    }
    parts
}

// ---------------------------------------------------------------------------------------------
// Prompts

const LANG: &str = "Write in the language the transcript is spoken in.";

fn page_notes_block(req: &NotesRequest) -> String {
    let n: String = req.page_notes.chars().take(3000).collect();
    if n.trim().is_empty() {
        String::new()
    } else {
        format!("\nWritten on the page before the meeting (agenda, attendees, background; use it for participants and context):\n<page_notes>\n{}\n</page_notes>\n", n.trim())
    }
}

/// Does the template ask for times in the notes ("[mm:ss]", timestamps, "horodatage"...)? Without it the
/// notes carry none: the times of the transcript are the app's own business, not a part of every summary.
pub fn structure_wants_times(structure: &str) -> bool {
    let f = fold(structure);
    [
        "mm:ss",
        "timestamp",
        "time stamp",
        "timecode",
        "horodat",
        "heure de chaque",
        "heure entre crochets",
        "time in brackets",
        "times in brackets",
    ]
    .iter()
    .any(|k| f.contains(k))
        || !times_in(structure).is_empty()
}

fn times_rule(wants: bool) -> &'static str {
    if wants {
        "When the lines of the transcript start with a time in brackets, write at the end of each decision, action and open question the time of the line it comes from, for example [12:31], and put no time anywhere else."
    } else {
        "The lines of the transcript may start with a time in brackets: never write a time, a timestamp or a [mm:ss] tag in the notes."
    }
}

/// "[12:31]", "[1:02:03]": the inside of a time tag.
fn is_clock(tag: &str) -> bool {
    let parts: Vec<&str> = tag.split(':').collect();
    (parts.len() == 2 || parts.len() == 3)
        && parts.iter().all(|p| !p.is_empty() && p.len() <= 2 && p.chars().all(|c| c.is_ascii_digit()))
}

/// Removes every "[mm:ss]" tag (and the space before it) from the notes.
pub fn strip_times(notes: &str) -> String {
    let mut out = String::with_capacity(notes.len());
    let mut rest = notes;
    while let Some(open) = rest.find('[') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        match after.find(']') {
            Some(close) if is_clock(&after[..close]) => {
                if out.ends_with(' ') {
                    out.pop();
                }
                rest = &after[close + 1..];
                if out.is_empty() || out.ends_with('\n') {
                    rest = rest.trim_start_matches(' ');
                }
            }
            _ => {
                out.push('[');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// A template written in French (more French than English function words, or a French section name).
fn looks_french(text: &str) -> bool {
    const FR: &[&str] = &[
        "le",
        "la",
        "les",
        "des",
        "du",
        "une",
        "pour",
        "avec",
        "dans",
        "est",
        "sont",
        "qui",
        "que",
        "et",
        "resume",
        "reunion",
        "prochaines",
        "etapes",
        "ordre",
        "jour",
        "cles",
        "ouvertes",
        "ressenti",
    ];
    const EN: &[&str] = &[
        "the", "and", "of", "to", "with", "for", "is", "are", "that", "this", "summary", "meeting", "next", "steps",
        "key", "open",
    ];
    let f = fold(text);
    let (mut fr, mut en) = (0, 0);
    for w in f.split(|c: char| !c.is_alphabetic()) {
        if FR.contains(&w) {
            fr += 1;
        }
        if EN.contains(&w) {
            en += 1;
        }
    }
    fr > en
}

/// The language of the notes. The template decides: a French template gets French notes, headings copied as
/// written; any other gets the language of the meeting, with the headings translated, so two languages are
/// never mixed.
fn notes_language_rule(structure: &str, transcript: &str) -> String {
    if !looks_french(structure) && looks_french(transcript) {
        "Language: the meeting is held in French. Write every word of the notes in French: headings (translate those of the template), decisions, actions and open points included, even when the template or a few lines of the meeting are in English. Names, products and quoted terms stay as they were said.".into()
    } else if looks_french(structure) {
        "Language: the template is in French. Write every word of the notes, headings included, in French, copy the template's headings exactly as written there and never mix in English. Names, products and quoted terms stay as they were said.".into()
    } else {
        "Language: write every word of the notes, headings included, in the language the transcript is spoken in, translating the template's headings into it, and never mix two languages. Names, products and quoted terms stay as they were said.".into()
    }
}

/// The section names of the template ("## Summary (3 lines), ## Decisions" gives "Summary; Decisions"), so the
/// reading steps know what the notes are for.
fn template_sections(structure: &str) -> String {
    let heads: Vec<String> = structure
        .split("## ")
        .skip(1)
        .map(|p| p.chars().take_while(|c| !matches!(c, '(' | ',' | '.' | ';' | ':' | '\n')).collect::<String>())
        .map(|h| h.trim().trim_start_matches('#').trim().to_string())
        .filter(|h| !h.is_empty())
        .collect();
    heads.join("; ").chars().take(600).collect()
}

fn single_pass_prompt(req: &NotesRequest, cleaned: &str, speakers: &[String]) -> Prompt {
    let times = times_rule(structure_wants_times(req.structure));
    let lang = notes_language_rule(req.structure, req.transcript);
    let system = format!(
        "{FORMAT} You turn the transcript of a recorded conversation into notes. The transcript is automatic speech recognition, so some words may be wrong: use the context to fix obvious errors, but never invent names, numbers, dates, decisions, tasks or owners that were not said. A decision is only what people explicitly agreed, a task only what somebody took on or was asked to do: the owner of a task is the person who took it on or was asked by name to do it, never the person who only raised the problem; a task somebody said has to be done but nobody took on stays in the list, with no owner; a joke, a remark or a suggestion is neither, and neither is a question, a draft or people thinking aloud about who should see or do what. Many meetings end without any decision: then say that none was taken and put the subject under the open points. A figure or date that was corrected during the meeting counts only in its last form. A date said without a year is the next one after the date of the meeting: the year of the meeting, or the following year when that day has already passed in it; never write another year. A past event (a pilot of 2024, a previous contract) is never a decision. Never write \"Speaker 1\" or the like in the notes: say \"a participant\" when nobody is named. If something is unclear, say it is unclear. The template in the task is the authority on the structure, the headings, their order, the length and the level of detail of the notes: follow it exactly and add nothing it does not ask for. {times}"
    );
    let user = format!(
        "Meeting: {}\nDate: {}\n{}{}{}\n<transcript>\n{}\n</transcript>\n\nTask: {}\n\n{lang}",
        req.title,
        req.date,
        speakers_line(speakers),
        page_notes_block(req),
        glossary_block(&all_glossary(req)),
        cleaned,
        req.structure
    );
    // low temperature: the notes extract what was said, and two runs on the same meeting must not differ
    Prompt { temperature: Some(0.1), ..Prompt::new(system, user) }
}

fn speakers_line(speakers: &[String]) -> String {
    if speakers.is_empty() {
        String::new()
    } else {
        format!("Speakers labelled in the transcript: {}\n", speakers.join(", "))
    }
}

/// What was found in the meeting, part by part, within `budget` characters: every part gets the same share, and
/// a part with more than its share is sampled from its start to its end.
fn overview(extracts: &[Extract], parts: usize, budget: usize) -> String {
    let share = budget / parts.max(1);
    let mut out = String::new();
    for p in 0..parts {
        let lines: Vec<String> = extracts
            .iter()
            .filter(|e| e.part == p)
            .map(|e| format!("- {}\n", e.text.chars().take(220).collect::<String>()))
            .collect();
        if lines.is_empty() {
            continue;
        }
        let size: usize = lines.iter().map(|l| l.chars().count()).sum();
        let average = (size / lines.len()).max(1);
        let keep = (share / average).clamp(1, lines.len());
        out.push_str(&format!("Part {} of {parts}:\n", p + 1));
        for k in 0..keep {
            out.push_str(&lines[k * lines.len() / keep]);
        }
    }
    out
}

fn context_prompt(req: &NotesRequest, extracts: &[Extract], parts: usize, speakers: &[String]) -> Prompt {
    let system = format!(
        "{FORMAT} You prepare the writer of the notes of a long meeting. You get what was noted in each part of the meeting, in order. Write a briefing of at most 120 words in plain text, as three lines: \"Purpose: …\", \"Main subjects: …\", \"Names and terms to keep as written: …\". The main subjects are those of the whole meeting, in the order they came up: the middle parts count as much as the first and the last one. Use only what the lines say, never guess. They come from automatic speech recognition, so names may be misspelled. {LANG}"
    );
    let user = format!(
        "Meeting: {}\nDate: {}\n{}{}\n<meeting>\n{}</meeting>",
        req.title,
        req.date,
        speakers_line(speakers),
        page_notes_block(req),
        overview(extracts, parts, 9000)
    );
    Prompt { max_tokens: Some(450), temperature: Some(0.1), ..Prompt::new(system, user) }
}

fn extract_prompt(
    context: &str,
    glossary: &str,
    sections: &str,
    part: &str,
    i: usize,
    n: usize,
    forced: bool,
) -> Prompt {
    let system = format!(
        "You read one part of a meeting transcript and list what it contains. The transcript is automatic speech recognition, so words may be wrong. Output only lines in these forms, nothing else:\n\
DECISION: what was decided | \"exact words from the part that show it\"\n\
ACTION: who | what must be done | due date, or - if not said | \"exact words from the part that show it\"\n\
FACT: subject | what was said, with every figure, name, date and reason\n\
QUESTION: an open question or a point still to settle, written as one complete sentence in your own words that names its subject | who should answer, or -\n\
Rules: each line of the part may start with its time in brackets; ignore the time in your answer. Use only this part. A decision is only what was explicitly agreed, and an action only what somebody committed to or was asked to do; each needs a quote of 4 to 15 words copied word for word from the part. If you cannot quote it, it is not a decision or an action: write it as a FACT. A joke, teasing, a remark about somebody's pay or looks and a figure of speech are never a decision or an action. A decision's quote must show that people agreed or chose; an action's quote must show a commitment or a request (\"I will\", \"we need to\", \"can you\"). A question is never a scrap of the transcript: write it as a complete sentence, and leave it out if you cannot say what it asks. Meeting mechanics and small talk are neither decisions nor actions: sharing a screen, showing or going back a slide, asking a question, giving the floor, agreeing to continue, getting coffee, greetings, who joins or leaves, when the meeting itself starts or ends. Never name a person who is not named in the part: if the speaker is not named, write the subject, not a name. Only what concerns the subject of the meeting counts. A proposal is a QUESTION. Name the organisation, city, product or person each FACT is about, so that facts about different subjects are never mixed. Copy figures exactly as said. Do not add anything that is not in the part. Do not repeat the briefing. At most 30 lines, most important first. Write NONE only when the part is nothing but greetings, small talk or trouble with the call itself. {LANG}"
    );
    let wanted = if sections.is_empty() {
        String::new()
    } else {
        format!("\nThe final notes have these sections, so keep a FACT for whatever belongs to them: {sections}\n")
    };
    let mut user = format!(
        "Briefing (may be incomplete):\n{context}\n{}{wanted}\nPart {i} of {n}:\n<part>\n{part}\n</part>",
        glossary_block(glossary)
    );
    if forced {
        user.push_str("\n\nThis part is not empty: people explain, decide and ask things about the subject of the meeting. List at least 8 FACT lines with what was said (figures, names, tools, reasons), then any DECISION, ACTION or QUESTION. Do not write NONE.");
    }
    Prompt { max_tokens: Some(1500), temperature: Some(0.1), ..Prompt::new(system, user) }
}

fn write_prompt(
    req: &NotesRequest,
    context: &str,
    speakers: &[String],
    extracts: &[Extract],
    stretches: &[(String, String)],
    missing: &str,
) -> Prompt {
    let wants_times = structure_wants_times(req.structure);
    let times = if wants_times {
        "A decision, action or open question that starts with a time in brackets keeps it: write the time in brackets at the end of its bullet, for example ... [12:31]; never invent a time and never put a time on anything else."
    } else {
        "Never write a time, a timestamp or a [mm:ss] tag in the notes."
    };
    let lang = notes_language_rule(req.structure, req.transcript);
    let system = format!(
        "{FORMAT} You write meeting notes from verified extracts of an automatic speech recognition transcript. Use only the extracts: never add a name, number, date, decision, action or owner that is not in them. The template in the task is the authority on the structure, the headings, their order, the length and the level of detail of the notes: follow it exactly and add nothing it does not ask for. If a section of the template has nothing in the extracts, keep its heading and say in one short line that nothing was said. Where the template asks for actions, write them as \"- [ ] Action (owner, due date)\" and every other list as plain \"- \" bullets, never as checkboxes and never with | separators. Never move an item from one list to another: Decisions come only from DECISIONS, Actions only from ACTIONS, Open points only from OPEN QUESTIONS. Open questions belong in Open points only. Write each open point as one complete sentence that can be read alone. A decision is a choice the participants agreed on and acted, never a joke, a remark about a person or an opinion: when there is none, say that no formal decision was taken. An action is a future task with an owner among the participants, never a gesture on the screen (sharing, going back a slide) and never a rhetorical request. {times} When the template gives no length, stay concise. Participants are only the speakers labelled in the transcript and the attendees written on the page. If an owner or a due date is not in an extract, write TBD. A date said without a year is the next one after the date of the meeting: the year of the meeting, or the following year when that day has already passed in it; never write another year. A past event (a pilot of 2024, a previous contract) is never a decision."
    );
    let user = format!(
        "Meeting: {}\nDate: {}\n{}{}\nBriefing (may be incomplete; its terms are spellings to keep, not people; use it only to understand the extracts):\n{}\n\n<extracts>\n{}</extracts>\n\nThe extracts were taken in order from the whole transcript, part by part, so the same subject may appear in several places: merge it. Every stretch of the meeting must appear in the notes, each in proportion to what was said in it: the last stretch must not weigh more than the others. They are the only source of the notes.{}\n\nTask: {}\n\n{lang}",
        req.title,
        req.date,
        speakers_line(speakers),
        page_notes_block(req),
        context,
        render_with_stretches(extracts, stretches),
        if missing.is_empty() {
            String::new()
        } else {
            format!("\n\nA first draft left out these stretches, which must now appear in the notes:\n{missing}")
        },
        req.structure
    );
    Prompt::new(system, user)
}

// ---------------------------------------------------------------------------------------------
// Extracts

#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
    Decision,
    Action,
    Fact,
    Question,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Extract {
    pub kind: Kind,
    pub text: String,
    /// When in the meeting it was said, "[12:31]", when the transcript has times.
    pub time: Option<String>,
    /// The part of the transcript it was found in (counted from 0).
    pub part: usize,
}

fn strip_bullet(l: &str) -> &str {
    l.trim().trim_start_matches(['-', '*', '•', ' ']).trim().trim_start_matches("**").trim()
}

/// Reads the model's answer for one part. Lines of any other form are ignored; a number that is not
/// in the part marks the line "(?)", an action owner who is not in the part becomes TBD.
pub fn parse_extracts(raw: &str, part: &str) -> Vec<Extract> {
    let part_numbers = number_set(part);
    let part_words = word_set(part);
    let part_lines: Vec<HashSet<String>> = part.lines().map(word_set).collect();
    let part_times: Vec<Option<&str>> = part.lines().map(|l| split_time(l).0).collect();
    let mut out = Vec::new();
    for line in crate::clean_answer(raw).lines() {
        let l = strip_bullet(line);
        let upper = l.to_uppercase();
        let (mut kind, rest) = if upper.starts_with("DECISION:") {
            (Kind::Decision, &l["DECISION:".len()..])
        } else if upper.starts_with("ACTION:") {
            (Kind::Action, &l["ACTION:".len()..])
        } else if upper.starts_with("FACT:") {
            (Kind::Fact, &l["FACT:".len()..])
        } else if upper.starts_with("QUESTION:") {
            (Kind::Question, &l["QUESTION:".len()..])
        } else {
            continue;
        };
        let mut text = rest.trim().trim_end_matches("**").trim().to_string();
        if text.is_empty() || text.eq_ignore_ascii_case("none") {
            continue;
        }
        let mut time: Option<String> = None;
        if matches!(kind, Kind::Decision | Kind::Action) {
            // a decision or an action needs words of the transcript that prove it, else it is only a fact
            let (body, quote) = split_quote(&text);
            let line = quote.as_deref().and_then(|q| quote_line(q, &part_lines));
            if line.is_none() || body.contains('?') {
                kind = Kind::Fact;
            }
            // words that show people agreed, or that somebody took the job: a joke or a remark shows neither
            let cues = if kind == Kind::Decision { DECISION_CUES } else { ACTION_CUES };
            if kind != Kind::Fact && !quote.as_deref().is_some_and(|q| has_cue(q, cues)) {
                kind = Kind::Fact;
            }
            time = line.and_then(|i| part_times.get(i).copied().flatten()).map(str::to_string);
            text = body;
        }
        if kind == Kind::Action {
            text = ground_owner(&text, &part_words);
        }
        if kind == Kind::Question && !is_clear_question(&text) {
            continue;
        }
        if unsupported_numbers(&text, &part_numbers) {
            text.push_str(" (?)");
        }
        if time.is_none() {
            time = best_line(&text, &part_lines).and_then(|i| part_times.get(i).copied().flatten()).map(str::to_string);
        }
        out.push(Extract { kind, text, time, part: 0 });
    }
    out
}

/// Words that show a decision was taken ("on part sur", "agreed"), once folded and without apostrophes.
const DECISION_CUES: &[&str] = &[
    "decid",
    "decision",
    "d accord",
    "on part sur",
    "on garde",
    "on retient",
    "on valide",
    "valide",
    "on choisit",
    "on prend",
    "on opte",
    "c est parti",
    "entendu",
    "retenu",
    "tranch",
    "on commence",
    "on lance",
    "on pousse",
    "on repousse",
    "on decale",
    "repousse",
    "decale",
    "on arrete",
    "on abandonne",
    "on va ",
    "agreed",
    "we agree",
    "let s go",
    "go with",
    "approved",
    "settled",
    "we will",
    "we ll",
    "we re going",
    "we are going",
    "we stop",
    "we start",
    "we keep",
    "we drop",
    "we postpone",
];

/// Words that show somebody took a task or was given one.
const ACTION_CUES: &[&str] = &[
    "je vais",
    "j vais",
    "je m en",
    "je dois",
    "je te ",
    "je vous ",
    "je relance",
    "je mets",
    "je mettrai",
    "je regarde",
    "je prends",
    "je prendrai",
    "je ferai",
    "je fais",
    "je reviens",
    "je clarifie",
    "je m occupe",
    "je reponds",
    "je repond",
    "on va",
    "on doit",
    "il faut",
    "faut que",
    "faudrait",
    "tu peux",
    "tu pourrais",
    "peux tu",
    "pouvez",
    "vous pouvez",
    "a toi",
    "a vous",
    "je verifie",
    "je vais verifier",
    "je note",
    "tu m ",
    "tu me ",
    "vous me ",
    "envoie moi",
    "on devrait",
    "i will",
    "i ll",
    "we will",
    "we ll",
    "going to",
    "need to",
    "needs to",
    "has to",
    "have to",
    "should",
    "must",
    "can you",
    "could you",
    "will you",
    "please",
    "let me",
    "i can",
    "i m going",
    "follow up",
];

fn has_cue(quote: &str, cues: &[&str]) -> bool {
    let q = format!(" {} ", fold(quote).replace(['\'', '-', ',', '.'], " "));
    cues.iter().any(|c| q.contains(c))
}

/// An open question is a sentence that can be read alone: not cut short, not a scrap of the transcript.
fn is_clear_question(text: &str) -> bool {
    let first = text.split('|').next().unwrap_or("").trim();
    first.split_whitespace().count() >= 5 && !first.contains("...") && !first.contains('…')
}

/// The line of the part that holds the words of an item the best, when at least two of its longer words are there.
fn best_line(text: &str, part_lines: &[HashSet<String>]) -> Option<usize> {
    let words: HashSet<String> = tokens(text).iter().map(|t| fold(t)).filter(|t| t.chars().count() >= 4).collect();
    let (i, n) = part_lines
        .iter()
        .enumerate()
        .map(|(i, l)| (i, words.iter().filter(|w| l.contains(*w)).count()))
        .max_by_key(|(_, n)| *n)?;
    (n >= 2).then_some(i)
}

/// "what | when | \"quote\"" into ("what | when", Some("quote")).
fn split_quote(text: &str) -> (String, Option<String>) {
    let fields: Vec<&str> = text.split('|').map(str::trim).collect();
    if let Some((last, rest)) = fields.split_last() {
        if !rest.is_empty() && last.starts_with(['"', '“', '«']) {
            let q = last.trim_matches(|c| matches!(c, '"' | '“' | '”' | '«' | '»')).trim();
            return (rest.join(" | "), Some(q.to_string()));
        }
    }
    (text.trim().to_string(), None)
}

/// The turn of the part that holds nearly all the words of the quote, if there is one.
fn quote_line(quote: &str, part_lines: &[HashSet<String>]) -> Option<usize> {
    let words: HashSet<String> = tokens(quote).iter().map(|t| fold(t)).filter(|t| t.chars().count() >= 2).collect();
    if words.len() < 3 {
        return None;
    }
    part_lines.iter().position(|l| words.iter().filter(|w| l.contains(*w)).count() * 100 >= words.len() * 85)
}

/// "who | what | when": the owner must be somebody named in the part, else TBD.
fn ground_owner(text: &str, part_words: &HashSet<String>) -> String {
    let mut fields: Vec<String> = text.split('|').map(|f| f.trim().to_string()).collect();
    if let Some(owner) = fields.first_mut() {
        let known = !owner.is_empty()
            && owner != "-"
            && owner
                .split(|c: char| !c.is_alphanumeric() && c != '\'' && c != '-')
                .filter(|w| w.chars().count() >= 3)
                .all(|w| part_words.contains(&fold(w)));
        if !known {
            *owner = "TBD".to_string();
        }
    }
    fields.join(" | ")
}

fn tokens(s: &str) -> Vec<String> {
    s.split(|c: char| !c.is_alphanumeric() && c != '\'' && c != '’' && c != '-')
        .filter(|w| !w.is_empty())
        .map(|w| w.trim_matches(['\'', '’', '-']).to_string())
        .filter(|w| !w.is_empty())
        .collect()
}

fn word_set(s: &str) -> HashSet<String> {
    tokens(s).iter().map(|w| fold(w)).collect()
}

/// Lowercase without accents, to compare spellings.
pub fn fold(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars().flat_map(char::to_lowercase) {
        match c {
            'à' | 'â' | 'ä' | 'á' | 'ã' | 'å' => out.push('a'),
            'é' | 'è' | 'ê' | 'ë' => out.push('e'),
            'î' | 'ï' | 'í' => out.push('i'),
            'ô' | 'ö' | 'ó' | 'õ' => out.push('o'),
            'ù' | 'û' | 'ü' | 'ú' => out.push('u'),
            'ç' => out.push('c'),
            'ñ' => out.push('n'),
            'œ' => out.push_str("oe"),
            '’' => out.push('\''),
            _ => out.push(c),
        }
    }
    out
}

/// Numbers in a text as plain digit strings: "41,500" and "41 500" both give "41500" (and "37", "000").
fn numbers_in(s: &str) -> Vec<String> {
    let chars: Vec<char> = s.chars().collect();
    let mut runs: Vec<(usize, usize)> = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i].is_ascii_digit() {
            let a = i;
            while i < chars.len() && chars[i].is_ascii_digit() {
                i += 1;
            }
            runs.push((a, i));
        } else {
            i += 1;
        }
    }
    let mut out = Vec::new();
    let mut k = 0;
    while k < runs.len() {
        let (a, b) = runs[k];
        let mut whole: String = chars[a..b].iter().collect();
        out.push(whole.clone());
        let mut end = b;
        let mut j = k + 1;
        while j < runs.len() {
            let (c, d) = runs[j];
            let sep_ok = c == end + 1 && matches!(chars[end], ',' | '.' | ' ' | '\u{a0}' | '\'' | '’');
            if sep_ok && d - c == 3 {
                whole.extend(chars[c..d].iter());
                out.push(whole.clone());
                end = d;
                j += 1;
            } else {
                break;
            }
        }
        k += 1;
    }
    out
}

fn number_set(s: &str) -> HashSet<String> {
    numbers_in(s).into_iter().collect()
}

/// Whether the text holds a number above 31 that the source does not have (small numbers are often spoken as words).
fn unsupported_numbers(text: &str, source_numbers: &HashSet<String>) -> bool {
    numbers_in(text)
        .iter()
        .any(|n| n.parse::<u64>().map(|v| v > 31).unwrap_or(true) && n.len() >= 2 && !source_numbers.contains(n))
}

/// Drops repeated lines (the overlap between parts reads some turns twice).
pub fn dedupe(items: Vec<Extract>) -> Vec<Extract> {
    let mut seen: Vec<(Kind, HashSet<String>)> = Vec::new();
    let mut out = Vec::new();
    for it in items {
        let toks: HashSet<String> =
            tokens(&it.text).iter().map(|t| fold(t)).filter(|t| t.chars().count() > 2).collect();
        if toks.is_empty() {
            continue;
        }
        let dup = seen.iter().any(|(k, s)| {
            *k == it.kind && {
                let inter = s.intersection(&toks).count() as f32;
                let union = (s.len() + toks.len()) as f32 - inter;
                let limit = if it.kind == Kind::Question { 0.5 } else { 0.7 };
                union > 0.0 && inter / union >= limit
            }
        });
        if !dup {
            seen.push((it.kind.clone(), toks));
            out.push(it);
        }
    }
    out
}

/// Keeps every decision, action and question, and thins the facts evenly when there are too many.
pub fn thin(items: Vec<Extract>, budget: usize) -> Vec<Extract> {
    let mut questions = 0;
    let items: Vec<Extract> = items
        .into_iter()
        .filter(|e| {
            if e.kind == Kind::Question {
                questions += 1;
                questions <= MAX_QUESTIONS
            } else {
                true
            }
        })
        .collect();
    let size = |v: &[Extract]| v.iter().map(|e| e.text.chars().count() + 12).sum::<usize>();
    if size(&items) <= budget {
        return items;
    }
    let fixed: usize = items.iter().filter(|e| e.kind != Kind::Fact).map(|e| e.text.chars().count() + 12).sum();
    let facts: Vec<&Extract> = items.iter().filter(|e| e.kind == Kind::Fact).collect();
    let room = budget.saturating_sub(fixed).max(1);
    let total: usize = facts.iter().map(|e| e.text.chars().count() + 12).sum::<usize>().max(1);
    let keep_ratio = (room as f32 / total as f32).min(1.0);
    let mut acc = 0.0f32;
    let mut out = Vec::new();
    for e in items {
        if e.kind == Kind::Fact {
            acc += keep_ratio;
            if acc < 1.0 {
                continue;
            }
            acc -= 1.0;
        }
        out.push(e);
    }
    out
}

/// The decisions, actions and questions as listed, then the facts as one summary per stretch of the meeting.
fn render_with_stretches(items: &[Extract], stretches: &[(String, String)]) -> String {
    if stretches.is_empty() {
        return render_extracts(items);
    }
    let rest: Vec<Extract> = items.iter().filter(|e| e.kind != Kind::Fact).cloned().collect();
    let mut s = render_extracts(&rest);
    s.push_str("THE MEETING, STRETCH BY STRETCH (in order):\n");
    for (label, text) in stretches {
        s.push_str(&format!("{label}\n{}\n\n", text.trim()));
    }
    s
}

/// Title of a stretch in the detailed notes: its times when the template wants times, else "Part 2 of 3".
fn stretch_title(label: &str, n: usize, total: usize, french: bool, wants_times: bool) -> String {
    if wants_times && label.starts_with('[') {
        label.replace(" to ", if french { " à " } else { " to " })
    } else if french {
        format!("Partie {n} sur {total}")
    } else {
        format!("Part {n} of {total}")
    }
}

/// The notes followed by the summary of every stretch of the meeting, under a heading of their own.
fn with_detailed_notes(notes: &str, stretches: &[(String, String)], titles: &[String], french: bool) -> String {
    if stretches.is_empty() {
        return notes.to_string();
    }
    let mut out = notes.trim_end().to_string();
    // collapsed: the notes stay short, the detail is one click away
    out.push_str(if french {
        "\n\n<details>\n<summary>Notes détaillées par tranche</summary>\n"
    } else {
        "\n\n<details>\n<summary>Detailed notes by stretch</summary>\n"
    });
    for ((_, text), title) in stretches.iter().zip(titles) {
        out.push_str(&format!("\n**{title}**\n\n{}\n", text.trim()));
    }
    out.push_str("\n</details>\n");
    out
}

/// "[00:00] to [12:31]" for the stretch made of these parts, or "stretch 2 of 3" when the transcript has no times.
fn stretch_label(parts: &[String], n: usize, total: usize) -> String {
    let first = parts.iter().flat_map(|p| p.lines()).find_map(|l| split_time(l).0);
    let last = parts.iter().flat_map(|p| p.lines()).filter_map(|l| split_time(l).0).next_back();
    match (first, last) {
        (Some(a), Some(b)) => format!("{a} to {b}"),
        _ => format!("stretch {n} of {total}"),
    }
}

fn block_prompt(
    context: &str,
    glossary: &str,
    label: &str,
    facts: &[Extract],
    structure: &str,
    transcript: &str,
) -> Prompt {
    let system = format!(
        "{FORMAT} You sum up one stretch of a meeting from verified extracts of an automatic speech recognition transcript. Write 3 to 8 bullets in the order of the meeting, one per subject, all in the same form: \"- [mm:ss] Subject: what was said, with its figures, names, dates and reasons\". The time is the one of the extract (leave it out when the extract has none); name the speaker or the person concerned when the extract names them. Use only the extracts: never add a name, number, decision or task that is not in them. Skip small talk, jokes, remarks about a person and gestures on the screen (sharing, going back a slide). {} The extract headings below are in English: translate everything, titles included.",
        notes_language_rule(structure, transcript)
    );
    let user = format!(
        "Briefing (may be incomplete):\n{context}\n{}Stretch {label}:\n<extracts>\n{}</extracts>",
        glossary_block(glossary),
        render_facts_timed(facts)
    );
    Prompt { max_tokens: Some(900), temperature: Some(0.1), ..Prompt::new(system, user) }
}

/// The facts of a stretch, each with its time when it has one.
fn render_facts_timed(items: &[Extract]) -> String {
    let mut s = String::from("FACTS (in the order of the meeting):\n");
    for e in items {
        s.push_str("- ");
        if let Some(t) = &e.time {
            s.push_str(t);
            s.push(' ');
        }
        s.push_str(&e.text);
        s.push('\n');
    }
    s
}

/// Words a stretch is recognised by in the notes: figures and words of six letters or more.
fn stretch_terms(text: &str) -> HashSet<String> {
    let mut t: HashSet<String> = word_set(text).into_iter().filter(|w| w.chars().count() >= 6).collect();
    t.extend(number_set(text));
    t
}

/// The stretches (by index) of which the notes keep no trace: fewer than two of their figures or longer words.
fn uncovered_stretches(notes: &str, stretches: &[(String, String)]) -> Vec<usize> {
    let mut have = word_set(notes);
    have.extend(number_set(notes));
    stretches
        .iter()
        .enumerate()
        .filter(|(_, (_, text))| {
            let terms = stretch_terms(text);
            let need = terms.len().min(2);
            need > 0 && terms.iter().filter(|w| have.contains(*w)).count() < need
        })
        .map(|(i, _)| i)
        .collect()
}

fn render_extracts(items: &[Extract]) -> String {
    let mut s = String::new();
    for (title, kind) in [
        ("DECISIONS (explicitly made)", Kind::Decision),
        ("ACTIONS (owner | action | due date)", Kind::Action),
        ("FACTS (in the order of the meeting)", Kind::Fact),
        ("OPEN QUESTIONS", Kind::Question),
    ] {
        let list: Vec<&Extract> = items.iter().filter(|e| e.kind == kind).collect();
        if list.is_empty() {
            continue;
        }
        s.push_str(title);
        s.push_str(":\n");
        for e in list {
            s.push_str("- ");
            if let (Some(t), true) = (&e.time, kind != Kind::Fact) {
                s.push_str(t);
                s.push(' ');
            }
            s.push_str(&e.text);
            s.push('\n');
        }
        s.push('\n');
    }
    s
}

// ---------------------------------------------------------------------------------------------
// Checking the notes against the transcript

/// One "Speaker N" and the participant it was taken for.
#[derive(Debug, Clone, PartialEq)]
pub struct Voice {
    pub label: String,
    pub name: String,
    pub sure: bool,
}

fn is_numbered_voice(label: &str) -> bool {
    let l = fold(label);
    ["speaker", "intervenant", "sprecher"].iter().any(|k| {
        l.strip_prefix(k).is_some_and(|r| !r.trim().is_empty() && r.trim().chars().all(|c| c.is_ascii_digit()))
    })
}

/// Does the transcript still hold voices known only by a number?
pub fn has_generic_voices(transcript: &str) -> bool {
    transcript.lines().any(|l| split_speaker(l).0.is_some_and(is_numbered_voice))
}

/// The participant a text stands for: a whole name, or a first name.
fn match_participant(text: &str, participants: &[String]) -> Option<String> {
    let t = fold(text);
    if t.is_empty() {
        return None;
    }
    participants
        .iter()
        .find(|p| fold(p) == t)
        .or_else(|| participants.iter().find(|p| fold(p).split_whitespace().next() == t.split_whitespace().next()))
        .cloned()
}

/// "Voix : Speaker 2 = Marc ; Speaker 3 = Paul (?)": the line the person can correct. Empty without voices.
pub fn voices_line(voices: &[Voice]) -> String {
    if voices.is_empty() {
        return String::new();
    }
    let items: Vec<String> =
        voices.iter().map(|v| format!("{} = {}{}", v.label, v.name, if v.sure { "" } else { " (?)" })).collect();
    format!("Voix : {}", items.join(" ; "))
}

/// Reads the "Voix : ..." line (or "Voices :") in a text; names that are not participants are dropped.
pub fn parse_voices(text: &str, participants: &[String]) -> Vec<Voice> {
    let mut out: Vec<Voice> = Vec::new();
    for l in text.lines() {
        let t = l.trim().trim_start_matches(['*', '-', ' ']);
        let Some((head, rest)) = t.split_once(':') else { continue };
        if !matches!(fold(head.trim_matches('*').trim()).as_str(), "voix" | "voices" | "stimmen") {
            continue;
        }
        for item in rest.split([';', '·', '|']) {
            let Some((label, name)) = item.split_once('=') else { continue };
            let label = label.trim().trim_matches('*').to_string();
            let sure = !name.contains("(?)");
            let name = name.replace("(?)", "");
            if !is_numbered_voice(&label) {
                continue;
            }
            if let Some(p) = match_participant(name.trim(), participants) {
                if !out.iter().any(|v| v.label == label) {
                    out.push(Voice { label, name: p, sure });
                }
            }
        }
    }
    out
}

/// Replaces the "Speaker N" label of every line by the name found for it ("Speaker N (?)" when not sure).
pub fn apply_voices(transcript: &str, voices: &[Voice]) -> String {
    if voices.is_empty() {
        return transcript.to_string();
    }
    let mut out: Vec<String> = Vec::new();
    for l in transcript.lines() {
        let (who, _) = split_speaker(l);
        let hit = who.and_then(|w| voices.iter().find(|v| v.label == w));
        match (who, hit) {
            (Some(w), Some(v)) => {
                let new = if v.sure { v.name.clone() } else { format!("{w} (?)") };
                out.push(l.replacen(w, &new, 1));
            }
            _ => out.push(l.to_string()),
        }
    }
    let mut s = out.join("\n");
    if transcript.ends_with('\n') {
        s.push('\n');
    }
    s
}

/// Characters of transcript shown to the model when it matches voices to names.
const VOICE_CHARS: usize = 14_000;

fn identify_prompt(transcript: &str, participants: &[String]) -> Prompt {
    let lines: Vec<&str> = transcript.lines().filter(|l| !l.trim().is_empty()).collect();
    let firsts: Vec<String> =
        participants.iter().filter_map(|p| fold(p).split_whitespace().next().map(str::to_string)).collect();
    let mut labels: Vec<String> = Vec::new();
    for l in &lines {
        if let (Some(w), _) = split_speaker(l) {
            if is_numbered_voice(w) && !labels.iter().any(|x| x == w) {
                labels.push(w.to_string());
            }
        }
    }
    // the first words of each voice, then the lines around a name being said (people greet and call each other)
    let mut keep = vec![false; lines.len()];
    for label in &labels {
        let mut n = 0;
        for (i, l) in lines.iter().enumerate() {
            if split_speaker(l).0 == Some(label.as_str()) && n < 6 {
                keep[i] = true;
                n += 1;
            }
        }
    }
    for (i, l) in lines.iter().enumerate() {
        let f = fold(l);
        if firsts.iter().any(|n| f.split_whitespace().any(|w| w.trim_matches(|c: char| !c.is_alphanumeric()) == n)) {
            keep[i.saturating_sub(1)] = true;
            keep[i] = true;
            if i + 1 < lines.len() {
                keep[i + 1] = true;
            }
        }
    }
    let mut shown = String::new();
    for (i, l) in lines.iter().enumerate() {
        if keep[i] {
            if shown.chars().count() + l.chars().count() > VOICE_CHARS {
                break;
            }
            shown.push_str(l);
            shown.push('\n');
        }
    }
    let system = "You match the anonymous voices of a meeting transcript to the participants. Answer with one line per voice, exactly: \"Speaker 2 = Marc | high\". The confidence is high (the person is addressed or introduces themselves, or the role is clear), medium (strong hints) or low (a guess). Use only names from the participant list. Write \"Speaker 2 = ? | low\" when nothing tells. Two voices are never the same person unless the transcript shows it. The transcript is automatic speech recognition, so names may be misspelled. Answer with the lines only.".to_string();
    let user = format!(
        "Participants: {}\nVoices to identify: {}\n\n<transcript>\n{}</transcript>",
        participants.join(", "),
        labels.join(", "),
        shown
    );
    Prompt { max_tokens: Some(300), temperature: Some(0.0), ..Prompt::new(system, user) }
}

/// Asks the model who each numbered voice is among the participants. Low confidence stays unsure ("(?)"),
/// a name given to several voices is kept for the surest one, a name outside the list is dropped.
pub fn identify_speakers(llm: Llm, transcript: &str, participants: &[String]) -> Result<Vec<Voice>, AiError> {
    let answer = llm(&identify_prompt(transcript, participants))?;
    Ok(parse_identification(&crate::clean_answer(&answer), participants))
}

pub fn parse_identification(answer: &str, participants: &[String]) -> Vec<Voice> {
    let mut found: Vec<(Voice, u8)> = Vec::new();
    for l in answer.lines() {
        let l = l.trim().trim_start_matches(['-', '*', ' ']);
        let Some((label, rest)) = l.split_once('=').or_else(|| l.split_once(':')) else { continue };
        let label = label.trim().trim_matches('*').to_string();
        if !is_numbered_voice(&label) {
            continue;
        }
        let (name, conf) = rest.split_once('|').unwrap_or((rest, ""));
        let name = name.split('(').next().unwrap_or(name).trim().trim_matches('*').trim();
        let c = fold(if conf.is_empty() { rest } else { conf });
        let level: u8 = if c.contains("high") || c.contains("haute") || c.contains("elev") {
            2
        } else if c.contains("medium") || c.contains("moyen") {
            1
        } else {
            0
        };
        let Some(p) = match_participant(name, participants) else { continue };
        found.push((Voice { label, name: p, sure: level >= 1 }, level));
    }
    found.sort_by_key(|(_, level)| std::cmp::Reverse(*level));
    let mut out: Vec<Voice> = Vec::new();
    for (v, _) in found {
        if out.iter().any(|o| o.name == v.name || o.label == v.label) {
            continue;
        }
        out.push(v);
    }
    out.sort_by(|a, b| a.label.cmp(&b.label));
    out
}

fn is_participants_line(l: &str) -> bool {
    let t = fold(l.trim().trim_start_matches(['#', '*', '-', ' ']));
    t.starts_with("participant") || t.starts_with("attendee") || t.starts_with("present") || t.starts_with("teilnehmer")
}

/// The attendees written on a page ("Participants: Julie, Luc (à distance), Marc et Paul", or a heading
/// followed by bullets), without the notes in brackets, each once. Empty when the page names none.
pub fn participants_in(page: &str) -> Vec<String> {
    fn heading(l: &str) -> bool {
        let t = fold(l.trim().trim_start_matches(['#', '*', '-', ' ']));
        ["participants", "participant", "attendees", "presents", "invites", "teilnehmer"]
            .iter()
            .any(|k| t.strip_prefix(k).is_some_and(|r| r.starts_with([':', ' ', '*']) || r.is_empty()))
    }
    fn names(s: &str) -> Vec<String> {
        let mut plain = String::new();
        let mut depth = 0u32;
        for c in s.chars() {
            match c {
                '(' | '[' => depth += 1,
                ')' | ']' => depth = depth.saturating_sub(1),
                '*' => {}
                _ if depth == 0 => plain.push(c),
                _ => {}
            }
        }
        // an address in <...> goes; a list cut by ";" holds "Last, First" entries (Outlook), turned around
        let plain = plain.split('<').map(|part| part.split_once('>').map_or(part, |x| x.1)).collect::<String>();
        let outlook = plain.contains(';');
        let items: Vec<String> = if outlook {
            plain.split(';').map(|it| turn_around(it.trim())).collect()
        } else {
            plain
                .replace(" et ", ",")
                .replace(" and ", ",")
                .replace(" und ", ",")
                .split([',', '/'])
                .map(str::to_string)
                .collect()
        };
        items
            .into_iter()
            .map(|n| n.trim().trim_matches('.').to_string())
            .filter(|n| n.chars().any(char::is_alphabetic) && n.split_whitespace().count() <= 4)
            .filter(|n| !is_role_label(n) && !is_room(n))
            .collect()
    }
    let lines: Vec<&str> = page.lines().collect();
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        if !heading(lines[i]) {
            i += 1;
            continue;
        }
        out.extend(names(lines[i].split_once(':').map_or("", |x| x.1)));
        i += 1;
        while i < lines.len() && lines[i].trim_start().starts_with("- ") {
            out.extend(names(&lines[i].trim_start()[2..]));
            i += 1;
        }
    }
    let mut seen = std::collections::HashSet::new();
    out.retain(|n| seen.insert(fold(n)));
    out
}

/// "Pichon, Dominique" (Outlook) becomes "Dominique Pichon"; anything else is left as it is.
fn turn_around(item: &str) -> String {
    match item.split_once(',') {
        Some((last, first)) if !first.contains(',') && !last.trim().is_empty() && !first.trim().is_empty() => {
            format!("{} {}", first.trim(), last.trim())
        }
        _ => item.to_string(),
    }
}

/// The words an invitation puts next to a name: the role, the answer. Never a person.
fn is_role_label(name: &str) -> bool {
    const LABELS: &[&str] = &[
        "required",
        "optional",
        "resource",
        "organizer",
        "organiser",
        "accepted",
        "declined",
        "tentative",
        "not responded",
        "none",
        "no response",
        "attendee",
        "ressource",
        "obligatoire",
        "facultatif",
        "organisateur",
        "accepte",
        "refuse",
        "provisoire",
        "sans reponse",
        "requis",
        "optionnel",
    ];
    let f = fold(name);
    LABELS.contains(&f.as_str())
}

/// A meeting room or a video-conference equipment ("CH CR 123 - VC"), not a person.
fn is_room(name: &str) -> bool {
    let f = fold(name);
    let words: Vec<&str> = f.split_whitespace().collect();
    f.ends_with(" vc")
        || f.contains(" - vc")
        || f.starts_with("salle ")
        || f.starts_with("room ")
        || (words.len() >= 3
            && words[0].len() == 2
            && matches!(words[1], "cr" | "mr" | "vc")
            && words[2].chars().any(|c| c.is_ascii_digit()))
        || f.contains("meeting room")
}

/// The participants of the notes are the people invited on the page, not only the voices that were named:
/// each invited name comes first, then anyone else the notes list who is not one of them.
pub fn list_the_invited(notes: &str, invited: &[String]) -> String {
    if invited.is_empty() {
        return notes.to_string();
    }
    let same = |a: &str, b: &str| {
        let (ta, tb) = (tokens(a), tokens(b));
        !ta.is_empty() && ta.iter().all(|w| tb.iter().any(|x| fold(x) == fold(w)))
            || !tb.is_empty() && tb.iter().all(|w| ta.iter().any(|x| fold(x) == fold(w)))
    };
    let lines: Vec<&str> = notes.lines().collect();
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        if !is_participants_line(lines[i]) {
            out.push(lines[i].to_string());
            i += 1;
            continue;
        }
        let head = lines[i].trim_end();
        let (label, inline) = match head.split_once(':') {
            Some((a, b)) => (format!("{a}:"), b.trim().trim_matches('*').trim().to_string()),
            None => (head.to_string(), String::new()),
        };
        let mut listed: Vec<String> =
            inline.split([',', ';']).map(|n| n.trim().to_string()).filter(|n| !n.is_empty()).collect();
        let mut j = i + 1;
        while j < lines.len() && lines[j].trim_start().starts_with("- ") {
            listed.push(lines[j].trim_start()[2..].trim().to_string());
            j += 1;
        }
        let mut all: Vec<String> = invited.to_vec();
        all.extend(listed.into_iter().filter(|n| !invited.iter().any(|v| same(v, n))));
        if label.trim_start().starts_with('#') {
            out.push(label.trim_end_matches(':').to_string());
            out.extend(all.iter().map(|n| format!("- {n}")));
        } else {
            out.push(format!("{} {}", label.trim_end(), all.join(", ")));
        }
        i = j;
    }
    out.join("\n")
}

/// Keeps in the participants list only people who are speakers of the transcript or named on the page.
/// A model that is given a list of terms to keep readily takes them for people.
pub fn clean_participants(notes: &str, speakers: &[String], page_notes: &str) -> String {
    let mut allowed = word_set(&speakers.join(" "));
    allowed.extend(word_set(page_notes));
    let known = |name: &str| {
        let t = tokens(name);
        !t.is_empty() && t.iter().all(|w| allowed.contains(&fold(w)))
    };
    let lines: Vec<&str> = notes.lines().collect();
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        if !is_participants_line(line) {
            out.push(line.to_string());
            i += 1;
            continue;
        }
        // the line itself, then the bullets that follow it
        let head = line.trim_end();
        let (label, inline) = match head.split_once(':') {
            Some((a, b)) => (format!("{a}:"), b.trim().trim_matches('*').trim().to_string()),
            None => (head.to_string(), String::new()),
        };
        let mut names: Vec<String> =
            inline.split([',', ';']).map(|n| n.trim().to_string()).filter(|n| !n.is_empty()).collect();
        let mut j = i + 1;
        while j < lines.len() && lines[j].trim_start().starts_with("- ") {
            names.push(lines[j].trim_start()[2..].trim().to_string());
            j += 1;
        }
        let kept: Vec<String> = names.into_iter().filter(|n| known(n)).collect();
        if !kept.is_empty() {
            if inline.is_empty() && label.trim_start().starts_with('#') {
                out.push(label.trim_end_matches(':').to_string());
                out.extend(kept.iter().map(|n| format!("- {n}")));
            } else {
                out.push(format!("{} {}", label.trim_end(), kept.join(", ")));
            }
        }
        i = j;
    }
    out.join("\n")
}

fn compact(s: &str) -> String {
    fold(s).chars().filter(|c| c.is_alphanumeric()).collect()
}

const NOTHING: &[&str] = &[
    "none",
    "aucun",
    "aucune",
    "nothing",
    "noexplicit",
    "nodecision",
    "noaction",
    "notmentioned",
    "nonmentionne",
    "nomention",
    "nodate",
    "nonespecified",
    "nonestated",
    "pasde",
    "na",
    "tbd",
];

/// Tidies the lists a small model writes its own way: sections that only say "none" go, checkboxes belong to
/// actions only, and "owner | action | date" becomes "Action (owner, date)".
pub fn tidy_lists(notes: &str) -> String {
    let mut sections: Vec<(Option<&str>, Vec<String>)> = vec![(None, Vec::new())];
    for line in notes.lines() {
        if line.starts_with("## ") {
            sections.push((Some(line), Vec::new()));
        } else if let Some(last) = sections.last_mut() {
            last.1.push(line.to_string());
        }
    }
    let mut out: Vec<String> = Vec::new();
    for (head, body) in sections {
        let is_actions = head.is_some_and(|h| {
            let f = fold(h);
            f.contains("action") || f.contains("aktion") || f.contains("todo") || f.contains("tache")
        });
        let text: String = body
            .iter()
            .map(|l| l.trim_start_matches(['-', '*', ' ', '[', ']', 'x']).trim())
            .collect::<Vec<_>>()
            .join(" ");
        let c = compact(&text);
        if head.is_some() && c.chars().count() < 60 && NOTHING.iter().any(|n| c.starts_with(n)) {
            continue;
        }
        out.extend(head.map(str::to_string));
        for l in body {
            let t = l.trim_start();
            let box_item = t.starts_with("- [ ] ") || t.starts_with("- [x] ") || t.starts_with("- [X] ");
            if box_item && !is_actions {
                out.push(format!("- {}", &t[6..]));
            } else if box_item && t[6..].contains(" | ") {
                let f: Vec<&str> = t[6..].split(" | ").map(str::trim).collect();
                let unknown = |o: &str| o.is_empty() || o == "-" || is_generic_speaker(o);
                let (owner, action, due) = match f.as_slice() {
                    [o, a] => (*o, *a, "-"),
                    [o, a, d, ..] => (*o, *a, *d),
                    _ => ("-", t[6..].trim(), "-"),
                };
                let owner = if unknown(owner) { "TBD" } else { owner };
                let due = if due.is_empty() || due == "-" { "TBD" } else { due };
                out.push(format!("- [ ] {action} ({owner}, {due})"));
            } else {
                out.push(l);
            }
        }
    }
    out.join("\n")
}

/// Removes sections whose whole content is a line of the template copied as it is (small models do that
/// for a section they have nothing for).
pub fn drop_echoed_sections(notes: &str, structure: &str) -> String {
    let tpl = compact(structure);
    let mut sections: Vec<(Option<&str>, Vec<&str>)> = vec![(None, Vec::new())];
    for line in notes.lines() {
        if line.starts_with("## ") {
            sections.push((Some(line), Vec::new()));
        } else if let Some(last) = sections.last_mut() {
            last.1.push(line);
        }
    }
    let mut out: Vec<&str> = Vec::new();
    for (head, body) in sections {
        if head.is_some() {
            let c = compact(&body.join(" "));
            if c.chars().count() >= 12 && tpl.contains(&c) {
                continue;
            }
        }
        out.extend(head);
        out.extend(body);
    }
    out.join("\n").trim().to_string()
}

/// Words of four letters or more, folded and cut to their first six letters ("planifier" and "planifie" meet):
/// what a line is recognised by.
fn long_words(s: &str) -> HashSet<String> {
    tokens(s).iter().map(|t| fold(t)).filter(|t| t.chars().count() >= 4).map(|t| t.chars().take(6).collect()).collect()
}

/// Byte ranges of the "[mm:ss]" tags of a line.
fn clock_tags(line: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(open) = line[from..].find('[') {
        let start = from + open;
        let Some(close) = line[start..].find(']') else { break };
        let end = start + close + 1;
        if is_clock(&line[start + 1..end - 1]) {
            out.push((start, end));
        }
        from = start + 1;
    }
    out
}

/// Puts back the real time on every line of the notes that carries one. The model copies times badly (a whole
/// list ends up at the start of one part), so each time is looked up again: the line of the transcript, or the
/// line and the next two, that shares the most words with the bullet, rare words counting more. A bullet that
/// matches nothing keeps the time it has (and `flag_times` marks it when it is far from any line).
pub fn fix_times(notes: &str, transcript: &str) -> String {
    let lines: Vec<(Option<&str>, HashSet<String>)> =
        transcript.lines().map(|l| (split_time(l.trim()).0, long_words(split_speaker(l.trim()).1))).collect();
    let mut windows: Vec<(&str, HashSet<String>)> = Vec::new();
    for (i, (time, _)) in lines.iter().enumerate() {
        if let Some(t) = time {
            let mut words = HashSet::new();
            for (_, w) in lines.iter().skip(i).take(3) {
                words.extend(w.iter().cloned());
            }
            windows.push((t, words));
        }
    }
    if windows.is_empty() {
        return notes.to_string();
    }
    let mut df: HashMap<&str, usize> = HashMap::new();
    for (_, w) in &windows {
        for x in w {
            *df.entry(x.as_str()).or_default() += 1;
        }
    }
    let mut out: Vec<String> = Vec::new();
    for line in notes.lines() {
        let tags = clock_tags(line);
        if tags.len() != 1 {
            out.push(line.to_string());
            continue;
        }
        let (a, b) = tags[0];
        let words = long_words(&format!("{} {}", &line[..a], &line[b..]));
        let mut best: Option<(f32, &str)> = None;
        for (tag, w) in &windows {
            let hits: Vec<&String> = words.iter().filter(|x| w.contains(*x)).collect();
            if hits.len() < 2 {
                continue;
            }
            let score: f32 = hits.iter().map(|x| 1.0 / df.get(x.as_str()).copied().unwrap_or(1) as f32).sum();
            // on a tie the later window wins: it is the one that starts at the line itself
            if best.is_none_or(|(s, _)| score >= s) {
                best = Some((score, tag));
            }
        }
        match best {
            Some((_, tag)) => out.push(format!("{}{}{}", &line[..a], tag, &line[b..])),
            None => out.push(line.to_string()),
        }
    }
    let mut s = out.join("\n");
    if notes.ends_with('\n') {
        s.push('\n');
    }
    s
}

fn clock_secs(tag: &str) -> Option<u32> {
    tag.trim_matches(['[', ']']).split(':').try_fold(0u32, |acc, n| Some(acc * 60 + n.trim().parse::<u32>().ok()?))
}

/// The lines of the transcript said within `around` seconds of `at`.
fn lines_around(transcript: &str, at: u32, around: u32) -> Vec<&str> {
    transcript
        .lines()
        .filter(|l| split_time(l.trim()).0.and_then(clock_secs).is_some_and(|t| t.abs_diff(at) <= around))
        .collect()
}

/// An action keeps the person it is given to only when that person is named around the moment it comes from,
/// or when the person recording ("Me") speaks there. Otherwise the model guessed, and the action is unassigned.
pub fn ground_owners(notes: &str, transcript: &str) -> String {
    let nobody = if looks_french(notes) { "Non attribué" } else { "Unassigned" };
    let mut out: Vec<String> = Vec::new();
    for line in notes.lines() {
        out.push(ground_owner_line(line, transcript, nobody).unwrap_or_else(|| line.to_string()));
    }
    let mut s = out.join("\n");
    if notes.ends_with('\n') {
        s.push('\n');
    }
    s
}

fn ground_owner_line(line: &str, transcript: &str, nobody: &str) -> Option<String> {
    let body_at = line.find("- [ ] ")? + 6;
    let body = &line[body_at..];
    let (a, b) = *clock_tags(line).first()?;
    let at = clock_secs(&line[a..b])?;
    // the model often starts with the word "Action": the person comes after it
    if let Some((label, rest)) = body.split_once(" \u{2014} ") {
        if ["action", "tache", "task"].contains(&fold(label.trim().trim_matches('*')).as_str()) {
            let plain = format!("{}{rest}", &line[..body_at]);
            return Some(ground_owner_line(&plain, transcript, nobody).unwrap_or(plain));
        }
    }
    let owner = body.split_once(" \u{2014} ")?.0.trim().trim_matches('*');
    let words: Vec<String> = owner.split_whitespace().map(fold).filter(|w| w.chars().count() >= 3).collect();
    let person = !words.is_empty()
        && owner.split_whitespace().count() <= 4
        && owner.chars().next().is_some_and(char::is_uppercase)
        && !is_generic_speaker(owner);
    if !person || ["tbd", "non attribue", "unassigned"].contains(&fold(owner).as_str()) {
        return None;
    }
    let near = lines_around(transcript, at, 60);
    if near.is_empty() {
        return None;
    }
    let named = near.iter().any(|l| {
        let l = fold(l);
        words.iter().any(|w| l.contains(w.as_str()))
    });
    let i_speak = near.iter().any(|l| {
        let (who, said) = split_speaker(l.trim());
        matches!(who.map(fold).as_deref(), Some("me" | "moi")) && said.split_whitespace().count() >= 4
    });
    if named || i_speak {
        return None;
    }
    Some(line.replacen(owner, nobody, 1))
}

/// Cleans the voices of a transcript before it is read. A "Speaker N" that says almost nothing (under 120 characters in all) is noise (a cough, a
/// word from the next room): it loses its label instead of being taken for a participant. A "Speaker N" that
/// is called by a first name of the user's vocabulary (in the first words of a turn) at least twice just before it answers ("Nina, tu as
/// d'autres points ?") takes that name. Labels that are real names, and "Me", are left alone.
pub fn tidy_speakers(transcript: &str, vocabulary: &str) -> String {
    struct Line<'a> {
        time: Option<&'a str>,
        who: Option<String>,
        text: &'a str,
        raw: &'a str,
    }
    let lines: Vec<Line> = transcript
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(|l| {
            let (who, text) = split_speaker(l);
            Line { time: split_time(l).0, who: who.map(str::to_string), text, raw: l }
        })
        .collect();
    let is_numbered = |w: &str| is_generic_speaker(w) && !matches!(fold(w).as_str(), "me" | "moi");
    let mut size: HashMap<String, (usize, usize)> = HashMap::new();
    for l in &lines {
        if let Some(w) = &l.who {
            let e = size.entry(w.clone()).or_default();
            e.0 += 1;
            e.1 += l.text.chars().count();
        }
    }
    let noise: HashSet<String> = size
        .iter()
        .filter(|(w, (n, chars))| is_numbered(w) && *n <= 8 && *chars <= 120)
        .map(|(w, _)| w.clone())
        .collect();
    // first names of the vocabulary
    let names: HashSet<String> = vocabulary
        .split([',', ';', '\n'])
        .map(str::trim)
        .filter(|w| {
            w.chars().count() >= 3
                && w.chars().next().is_some_and(char::is_uppercase)
                && w.chars().all(|c| c.is_alphabetic() || c == '-')
        })
        .map(fold)
        .collect();
    let mut votes: HashMap<(String, String), usize> = HashMap::new();
    for (i, l) in lines.iter().enumerate() {
        let Some(me) = &l.who else { continue };
        // a name is called when it opens the turn (three words at most before it) and is followed by a comma, a question mark or "tu", "vous",
        // "c'est à toi": "Hugo et Marc, je pense..." talks about them, it does not call them
        let f = fold(l.text);
        let call = names
            .iter()
            .filter_map(|n| {
                let pos = f.match_indices(n.as_str()).find_map(|(i, _)| {
                    let alone = !f[..i].chars().next_back().is_some_and(char::is_alphanumeric)
                        && !f[i + n.len()..].starts_with(|c: char| c.is_alphanumeric());
                    (f[..i].split_whitespace().count() <= 3 && alone).then_some(i)
                })?;
                let rest = &f[pos + n.len()..];
                let r = rest.trim_start();
                let called = rest.starts_with([',', '?'])
                    || ["tu ", "t'", "c'est a toi", "vous "].iter().any(|k| r.starts_with(k));
                called.then(|| (pos, n.clone()))
            })
            .min_by_key(|(pos, _)| *pos)
            .map(|(_, n)| n);
        let Some(name) = call else { continue };
        let answer = lines.iter().skip(i + 1).take(3).filter_map(|n| n.who.as_ref()).find(|w| *w != me);
        if let Some(w) = answer {
            if is_numbered(w) && !noise.contains(w) {
                *votes.entry((name, w.clone())).or_default() += 1;
            }
        }
    }
    let mut rename: HashMap<String, String> = HashMap::new();
    let mut ranked: Vec<(&(String, String), &usize)> = votes.iter().filter(|(_, v)| **v >= 2).collect();
    ranked.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
    for ((name, who), _) in ranked {
        if !rename.contains_key(who) && !rename.values().any(|n| fold(n) == *name) {
            let shown: String = vocabulary
                .split([',', ';', '\n'])
                .map(str::trim)
                .find(|w| fold(w) == *name)
                .unwrap_or(name)
                .to_string();
            rename.insert(who.clone(), shown);
        }
    }
    let mut out = Vec::new();
    for l in &lines {
        match &l.who {
            Some(w) if noise.contains(w) => match l.time {
                Some(t) => out.push(format!("{t} {}", l.text)),
                None => out.push(l.text.to_string()),
            },
            Some(w) if rename.contains_key(w) => match l.time {
                Some(t) => out.push(format!("{t} {} : {}", rename[w], l.text)),
                None => out.push(format!("{} : {}", rename[w], l.text)),
            },
            _ => out.push(l.raw.to_string()),
        }
    }
    out.join("\n")
}

/// Marks "(?)" on every line of the notes holding a number or a proper name that neither the transcript nor
/// `allowed` (template, title, date) contains. Returns the notes and how many lines were marked.
pub fn flag_unsupported(notes: &str, transcript: &str, allowed: &str) -> (String, usize) {
    let mut numbers = number_set(transcript);
    numbers.extend(number_set(allowed));
    let mut words = word_set(transcript);
    words.extend(word_set(allowed));
    let mut flagged = 0;
    let mut out: Vec<String> = Vec::new();
    for line in notes.lines() {
        let t = line.trim_start();
        // headings and bold topic titles are the model's own words, not facts
        let is_title = t.starts_with("**") && t.trim_end().ends_with("**") && t.matches("**").count() == 2;
        if t.starts_with('#') || t.is_empty() || is_title || line.contains("(?)") {
            out.push(line.to_string());
            continue;
        }
        let bad = unsupported_numbers(line, &numbers) || has_unknown_name(line, &words);
        if bad {
            flagged += 1;
            out.push(format!("{} (?)", line.trim_end()));
        } else {
            out.push(line.to_string());
        }
    }
    let mut s = out.join("\n");
    if notes.ends_with('\n') {
        s.push('\n');
    }
    (s, flagged)
}

/// Seconds of every "[mm:ss]" or "[h:mm:ss]" in a text.
pub fn times_in(text: &str) -> Vec<u32> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(open) = rest.find('[') {
        let after = &rest[open + 1..];
        let Some(close) = after.find(']') else { break };
        let parts: Vec<&str> = after[..close].split(':').collect();
        let ok = (parts.len() == 2 || parts.len() == 3)
            && parts.iter().all(|p| !p.is_empty() && p.len() <= 2 && p.chars().all(|c| c.is_ascii_digit()));
        if ok {
            out.push(parts.iter().fold(0u32, |acc, p| acc * 60 + p.parse::<u32>().unwrap_or(0)));
        }
        rest = &after[close + 1..];
    }
    out
}

/// How far a time in the notes may be from a line of the transcript (lines start where a piece starts, and
/// a piece lasts up to 25 seconds).
const TIME_SLACK: u32 = 30;

/// Marks "(?)" on every line of the notes citing a time that no line of the transcript is near. Returns the
/// notes and how many lines were marked. A transcript without times leaves the notes as they are.
pub fn flag_times(notes: &str, transcript: &str) -> (String, usize) {
    let known = times_in(transcript);
    if known.is_empty() {
        return (notes.to_string(), 0);
    }
    let mut flagged = 0;
    let mut out: Vec<String> = Vec::new();
    for line in notes.lines() {
        let wrong = times_in(line).iter().any(|t| !known.iter().any(|k| k.abs_diff(*t) <= TIME_SLACK));
        if wrong && !line.contains("(?)") {
            flagged += 1;
            out.push(format!("{} (?)", line.trim_end()));
        } else {
            out.push(line.to_string());
        }
    }
    let mut s = out.join("\n");
    if notes.ends_with('\n') {
        s.push('\n');
    }
    (s, flagged)
}

fn has_unknown_name(line: &str, known: &HashSet<String>) -> bool {
    // text after markup, split in words keeping where a sentence starts
    let mut start = true;
    let mut word = String::new();
    let mut found = false;
    let mut chars = line.chars().peekable();
    let flush = |word: &mut String, start: &mut bool, found: &mut bool| {
        if word.is_empty() {
            return;
        }
        let w = word.trim_matches(['\'', '’', '-']).to_string();
        let first_upper = w.chars().next().is_some_and(|c| c.is_uppercase());
        let all_upper = w.chars().all(|c| !c.is_lowercase());
        if !*start
            && first_upper
            && !all_upper
            && w.chars().count() >= 3
            && !known.contains(&fold(&w))
            && !known.contains(&fold(w.split(['\'', '’']).next_back().unwrap_or(&w)))
        {
            *found = true;
        }
        *start = false;
        word.clear();
    };
    while let Some(c) = chars.next() {
        if c.is_alphanumeric() || ((c == '\'' || c == '’' || c == '-') && !word.is_empty()) {
            word.push(c);
        } else {
            flush(&mut word, &mut start, &mut found);
            if matches!(c, '.' | ':' | '?' | '!' | ';' | '|' | '(' | '—' | '–') {
                start = true;
            }
            // closing markup of a bold title: what follows starts a sentence
            if c == '*' && chars.peek() != Some(&'*') && line.contains("**") {
                start = true;
            }
        }
    }
    flush(&mut word, &mut start, &mut found);
    found
}

#[cfg(test)]
mod tests;
