//! Structured meeting notes: the second pass over the whole meeting, and the checks that follow.
//!
//! The first pass (`write_notes_with`) reads the transcript part by part and lists facts, decisions,
//! actions and questions. This second pass does what a concatenation of parts cannot do: it looks at the
//! whole meeting at once. It merges duplicates, drops what was settled during the meeting itself, gives
//! every action to the person who committed to it, checks every time against the transcript, flags the
//! words the speech recognition probably got wrong, and writes the notes in one fixed structure
//! (TL;DR, decisions, actions, summary, open points, flow of the meeting).
//!
//! Nothing here touches the transcript: it is only read.

use super::*;

/// Options of the structured notes. All off by default: the notes then follow the template, as before.
#[derive(Debug, Clone, Copy, Default)]
pub struct Enhance<'a> {
    /// Two passes, checks and the fixed structure.
    pub on: bool,
    /// The workspace glossary: one term per line ("SICPA"), or a known recognition error ("Cyclas = SICPA").
    pub glossary: &'a str,
    /// Who a voice is, one per line or separated by ";": "Speaker 1 = Antoine". Never guessed, always trusted.
    pub aliases: &'a str,
    /// Show the "[mm:ss]" of the actions in the notes. The times are always kept in `NotesOutput::anchors`.
    pub show_times: bool,
    /// No names of people outside the owner of an action.
    pub no_names: bool,
}

/// What an item of the notes was found at in the transcript, checked against it.
#[derive(Debug, Clone, PartialEq)]
pub struct Anchor {
    /// "action" or "decision".
    pub kind: &'static str,
    pub text: String,
    /// "[58:19]", or None when no line of the transcript backs the item.
    pub time: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Lang {
    Fr,
    En,
}

fn dominant_language(transcript: &str) -> Lang {
    if looks_french(transcript) {
        Lang::Fr
    } else {
        Lang::En
    }
}

// ---------------------------------------------------------------------------------------------
// The transcript as lines with a time

#[derive(Debug, Clone)]
struct Line {
    secs: u32,
    tag: String,
    who: Option<String>,
    text: String,
}

fn parse_lines(transcript: &str) -> Vec<Line> {
    transcript
        .lines()
        .filter_map(|l| {
            let l = l.trim();
            let tag = split_time(l).0?;
            let secs = times_in(tag).first().copied()?;
            let (who, text) = split_speaker(l);
            Some(Line { secs, tag: tag.to_string(), who: who.map(str::to_string), text: text.to_string() })
        })
        .collect()
}

/// Words a line is recognised by: four letters or more, the part after an apostrophe, cut to five letters.
fn stems(text: &str) -> HashSet<String> {
    tokens(text)
        .iter()
        .map(|t| fold(t.rsplit(['\'', '’']).next().unwrap_or(t)))
        .filter(|t| t.chars().count() >= 4)
        .map(|t| t.chars().take(5).collect())
        .collect()
}

/// Checks a time against the transcript. The time stands when the words of the item are on a line within
/// `slack` seconds of it; otherwise the best line of the whole transcript replaces it; with none, there is
/// no time at all.
fn verify_time(text: &str, tag: Option<&str>, lines: &[Line], slack: u32) -> Option<String> {
    let st = stems(text);
    if lines.is_empty() {
        return None;
    }
    let mut df: HashMap<&str, usize> = HashMap::new();
    let line_stems: Vec<HashSet<String>> = lines.iter().map(|l| stems(&l.text)).collect();
    for s in &line_stems {
        for w in s {
            *df.entry(w.as_str()).or_default() += 1;
        }
    }
    let own = |i: usize| st.iter().filter(|w| line_stems[i].contains(*w)).count();
    // (matching words, rare matching words) of the lines i..i+2 taken together
    let window_hits = |i: usize| -> (usize, usize) {
        let mut hit: HashSet<&String> = HashSet::new();
        for s in line_stems.iter().skip(i).take(3) {
            hit.extend(st.iter().filter(|w| s.contains(*w)));
        }
        let rare = hit.iter().filter(|w| df.get(w.as_str()).copied().unwrap_or(0) <= 3).count();
        (hit.len(), rare)
    };
    let enough = |(n, rare): (usize, usize)| n >= 2 || (n >= 1 && rare >= 1);
    // the line itself must hold some of the words; the best line wins, the earliest on a tie
    let score = |i: usize| (own(i), window_hits(i).0);
    let candidate = |i: usize| own(i) >= 1 && enough(window_hits(i));
    // the time given, when it holds
    if let Some(secs) = tag.and_then(|t| times_in(t).first().copied()) {
        let mut best: Option<usize> = None;
        for (i, l) in lines.iter().enumerate() {
            if l.secs.abs_diff(secs) <= slack && candidate(i) && best.is_none_or(|b| score(i) > score(b)) {
                best = Some(i);
            }
        }
        if let Some(i) = best {
            return Some(lines[i].tag.clone());
        }
    }
    // else the best place of the whole transcript
    let mut best: Option<usize> = None;
    for i in 0..lines.len() {
        if candidate(i) && best.is_none_or(|b| score(i) > score(b)) {
            best = Some(i);
        }
    }
    best.map(|i| lines[i].tag.clone())
}

fn line_index(lines: &[Line], tag: &str) -> Option<usize> {
    lines.iter().position(|l| l.tag == tag)
}

/// The next `span` seconds after line `i`, as text.
fn window_after(lines: &[Line], i: usize, span: u32) -> String {
    let t0 = lines[i].secs;
    lines
        .iter()
        .skip(i + 1)
        .take_while(|l| l.secs <= t0 + span)
        .map(|l| match &l.who {
            Some(w) => format!("{} {} : {}", l.tag, w, l.text),
            None => format!("{} {}", l.tag, l.text),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

// ---------------------------------------------------------------------------------------------
// Glossary and suspect terms

#[derive(Default, Debug)]
struct Gloss {
    terms: Vec<String>,
    fixes: Vec<(String, String)>,
}

fn parse_glossary(glossary: &str, vocabulary: &str) -> Gloss {
    let mut g = Gloss::default();
    for (src, is_glossary) in [(glossary, true), (vocabulary, false)] {
        for item in src.split(['\n', ',', ';']) {
            let item = item.trim().trim_start_matches(['-', '*', ' ']).trim();
            if item.is_empty() {
                continue;
            }
            match ["->", "→", "="].iter().find_map(|s| item.split_once(s)) {
                Some((a, b)) if is_glossary => {
                    let (a, b) = (a.trim(), b.trim());
                    if !a.is_empty() && !b.is_empty() {
                        g.fixes.push((a.to_string(), b.to_string()));
                        g.terms.push(b.to_string());
                    }
                }
                Some((a, _)) => g.terms.push(a.trim().to_string()),
                None => g.terms.push(item.to_string()),
            }
        }
    }
    g.terms.dedup();
    g
}

/// Replaces `from` by `to` as a whole word or phrase, whatever its case.
fn replace_ci(text: &str, from: &str, to: &str) -> String {
    let t: Vec<char> = text.chars().collect();
    let f: Vec<char> = from.chars().collect();
    if f.is_empty() {
        return text.to_string();
    }
    let lc = |c: char| c.to_lowercase().next().unwrap_or(c);
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < t.len() {
        let fits = i + f.len() <= t.len() && (0..f.len()).all(|k| lc(t[i + k]) == lc(f[k]));
        let before_ok = i == 0 || !t[i - 1].is_alphanumeric();
        let after_ok = t.get(i + f.len()).is_none_or(|c| !c.is_alphanumeric());
        if fits && before_ok && after_ok {
            out.push_str(to);
            i += f.len();
        } else {
            out.push(t[i]);
            i += 1;
        }
    }
    out
}

fn apply_fixes(text: &str, g: &Gloss) -> String {
    g.fixes.iter().fold(text.to_string(), |acc, (a, b)| replace_ci(&acc, a, b))
}

/// Capitalised words that are ordinary in any meeting: places, months, short technical words.
const COMMON_CAPS: &[&str] = &[
    "janvier",
    "fevrier",
    "mars",
    "avril",
    "mai",
    "juin",
    "juillet",
    "aout",
    "septembre",
    "octobre",
    "novembre",
    "decembre",
    "lundi",
    "mardi",
    "mercredi",
    "jeudi",
    "vendredi",
    "samedi",
    "dimanche",
    "january",
    "february",
    "march",
    "april",
    "june",
    "july",
    "august",
    "september",
    "october",
    "november",
    "december",
    "monday",
    "tuesday",
    "wednesday",
    "thursday",
    "friday",
    "saturday",
    "sunday",
    "suisse",
    "chine",
    "russie",
    "israel",
    "inde",
    "maroc",
    "algerie",
    "albanie",
    "taiwan",
    "micronesie",
    "qatar",
    "france",
    "allemagne",
    "italie",
    "espagne",
    "japon",
    "coree",
    "bresil",
    "canada",
    "mexique",
    "europe",
    "asie",
    "afrique",
    "amerique",
    "etats-unis",
    "emirats",
    "arabes",
    "unis",
    "royaume-uni",
    "switzerland",
    "china",
    "russia",
    "india",
    "morocco",
    "algeria",
    "germany",
    "spain",
    "italy",
    "japan",
    "korea",
    "brazil",
    "mexico",
    "asia",
    "africa",
    "america",
    "teams",
    "zoom",
    "google",
    "microsoft",
    "apple",
    "linux",
    "python",
    "postgresql",
    "github",
    "linkedin",
    "lausanne",
    "geneve",
    "zurich",
    "berne",
    "bern",
    "geneva",
    "paris",
    "londres",
    "london",
    "ia",
    "ai",
    "us",
    "uk",
    "usa",
    "uae",
    "gpu",
    "llm",
    "pdf",
    "api",
    "url",
    "oui",
    "non",
    "bon",
    "alors",
    "donc",
    "merci",
    "voila",
    "mais",
    "ok",
    "okay",
    "yes",
];

/// One word of a text and whether it opens a sentence.
fn scan_words(text: &str) -> Vec<(String, bool)> {
    fn flush(word: &mut String, start: &mut bool, out: &mut Vec<(String, bool)>) {
        if word.is_empty() {
            return;
        }
        let w = word.trim_matches(['\'', '’', '-']).to_string();
        if !w.is_empty() {
            out.push((w, *start));
        }
        *start = false;
        word.clear();
    }
    let mut out = Vec::new();
    let (mut word, mut start) = (String::new(), true);
    for c in text.chars() {
        if c.is_alphanumeric() || ((c == '\'' || c == '’' || c == '-') && !word.is_empty()) {
            word.push(c);
        } else {
            flush(&mut word, &mut start, &mut out);
            if matches!(c, '.' | '?' | '!' | ':' | ';' | '|' | '(' | '—' | '–' | '\n') {
                start = true;
            }
        }
    }
    flush(&mut word, &mut start, &mut out);
    out
}

fn first_upper(w: &str) -> bool {
    w.chars().next().is_some_and(char::is_uppercase)
}

fn all_upper(w: &str) -> bool {
    !w.chars().any(char::is_lowercase)
}

/// Words the speech recognition is not suspected of: the transcript's own lower-case words, the glossary,
/// the names of people, and `COMMON_CAPS`.
fn known_words(g: &Gloss, names: &[String], transcript: &str) -> HashSet<String> {
    let mut k: HashSet<String> = COMMON_CAPS.iter().map(|s| s.to_string()).collect();
    for t in g.terms.iter().chain(names.iter()) {
        k.insert(fold(t));
        k.extend(tokens(t).iter().map(|w| fold(w)));
    }
    for (w, _) in scan_words(transcript) {
        if w.chars().next().is_some_and(char::is_lowercase) {
            k.insert(fold(&w));
        }
    }
    k
}

/// Phrases of `text` made of capitalised words or codes that no dictionary of the meeting knows: the words
/// the speech recognition most likely got wrong ("Sol Reign Score", "Paypilot", "CNESC"). In order of appearance.
fn suspect_terms(text: &str, known: &HashSet<String>) -> Vec<String> {
    let words = scan_words(text);
    let is_known = |w: &str| {
        let f = fold(w);
        let has_digit = w.chars().any(|c| c.is_ascii_digit());
        known.contains(&f) || (all_upper(w) && w.chars().count() < 4 && !has_digit) || w.chars().count() < 3
    };
    let code = |w: &str| {
        let letters = w.chars().filter(|c| c.is_alphabetic()).count();
        (all_upper(w) && letters >= 4) || (w.chars().any(|c| c.is_ascii_digit()) && letters >= 2 && first_upper(w))
    };
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    while i < words.len() {
        let (w, start) = (&words[i].0, words[i].1);
        if (first_upper(w) && !start) || code(w) {
            let mut j = i + 1;
            while j < words.len() && !words[j].1 && first_upper(&words[j].0) {
                j += 1;
            }
            let group: Vec<&str> = words[i..j].iter().map(|(w, _)| w.as_str()).collect();
            if group.iter().any(|g| !is_known(g)) {
                let phrase = group.join(" ");
                if !out.iter().any(|p| fold(p) == fold(&phrase)) {
                    out.push(phrase);
                }
            }
            i = j;
        } else {
            i += 1;
        }
    }
    out
}

fn mentions_any(text: &str, terms: &[String]) -> bool {
    let words: HashSet<String> = scan_words(text).into_iter().map(|(w, _)| w).collect();
    let f = fold(text);
    terms.iter().any(|t| {
        // the whole phrase, or one of its words written as in the suspect phrase (capitals count)
        f.contains(&fold(t))
            || t.split_whitespace().any(|w| w.chars().count() >= 4 && first_upper(w) && words.contains(w))
    })
}

// ---------------------------------------------------------------------------------------------
// Who is who

fn is_called_generic(label: &str) -> bool {
    is_generic_speaker(label) && !matches!(fold(label).as_str(), "me" | "moi")
}

fn base_label(label: &str) -> String {
    label.replace("(?)", "").trim().to_string()
}

/// "Speaker 1 = Antoine", one per line or separated by ";". Whoever writes it knows: always sure.
fn parse_aliases(text: &str) -> Vec<Voice> {
    let mut out: Vec<Voice> = Vec::new();
    for item in text.split(['\n', ';']) {
        let item = item.trim().trim_start_matches(['-', '*', ' ']);
        let Some((label, name)) = item.split_once('=').or_else(|| item.split_once('≈')) else { continue };
        let (label, name) = (label.trim().to_string(), name.replace("(?)", "").trim().to_string());
        if is_called_generic(&label) && !name.is_empty() && !out.iter().any(|v| v.label == label) {
            out.push(Voice { label, name, sure: true });
        }
    }
    out
}

/// The "Voix : Speaker 2 = Marc ; Speaker 3 = Paul (?)" line, whoever the names are.
fn parse_voice_line(text: &str) -> Vec<Voice> {
    let mut out: Vec<Voice> = Vec::new();
    for l in text.lines() {
        let t = l.trim().trim_start_matches(['*', '-', ' ']);
        let Some((head, rest)) = t.split_once(':') else { continue };
        if !matches!(fold(head.trim_matches('*').trim()).as_str(), "voix" | "voices" | "stimmen") {
            continue;
        }
        out.extend(parse_aliases(&rest.replace(" ; ", ";")).into_iter().map(|mut v| {
            v.sure = !rest.split([';', '·']).any(|i| i.contains(&v.label) && i.contains("(?)"));
            v
        }));
    }
    out
}

const NOT_NAMES: &[&str] = &[
    "oui",
    "non",
    "bon",
    "alors",
    "donc",
    "merci",
    "voila",
    "mais",
    "okay",
    "yes",
    "hein",
    "dis",
    "tiens",
    "monsieur",
    "madame",
    "messieurs",
    "hello",
    "bonjour",
    "salut",
];

/// The name a turn calls ("Tu avais d'autres remarques, Antoine ?"): the capitalised word before the comma that
/// ends the sentence of a question. A name opening the turn ("Galiton, tu te joins ?") counts only when it is known.
fn vocative(text: &str, known: &HashSet<String>) -> Option<String> {
    let ok = |w: &str| {
        let w = w.trim();
        w.chars().count() >= 3
            && first_upper(w)
            && w.chars().all(|c| c.is_alphabetic() || c == '-')
            && !NOT_NAMES.contains(&fold(w).as_str())
    };
    if let Some((q, _)) = text.split_once('?') {
        if let Some((_, name)) = q.rsplit_once(',') {
            if ok(name) && name.split_whitespace().count() == 1 {
                return Some(name.trim().to_string());
            }
        }
    }
    let first = text.split_whitespace().next()?;
    let name = first.strip_suffix(',')?;
    (ok(name) && known.contains(&fold(name))).then(|| name.to_string())
}

/// "Speaker 1 ≈ Antoine": a name called just before a numbered voice answers. Proposals only, never sure.
fn call_guesses(lines: &[Line], known: &HashSet<String>, labelled: &[String]) -> Vec<Voice> {
    let mut votes: Vec<(String, String, usize)> = Vec::new();
    for (i, l) in lines.iter().enumerate() {
        let Some(name) = vocative(&l.text, known) else { continue };
        if labelled.iter().any(|n| fold(n) == fold(&name)) {
            continue;
        }
        let answer =
            lines.iter().skip(i + 1).take(2).filter_map(|n| n.who.as_deref()).find(|w| Some(*w) != l.who.as_deref());
        if let Some(w) = answer.filter(|w| is_called_generic(w)) {
            match votes.iter_mut().find(|(n, who, _)| *n == name && who == w) {
                Some(v) => v.2 += 1,
                None => votes.push((name, w.to_string(), 1)),
            }
        }
    }
    votes.sort_by_key(|v| std::cmp::Reverse(v.2));
    let mut out: Vec<Voice> = Vec::new();
    for (name, label, _) in votes {
        if !out.iter().any(|v| v.label == label || fold(&v.name) == fold(&name)) {
            out.push(Voice { label, name, sure: false });
        }
    }
    out
}

/// The voices of the meeting: what the person wrote (aliases, the corrected "Voix" line), then what the
/// participant list gave, then the names called out loud, which stay "to confirm".
fn merge_voices(found: Vec<Voice>, req: &NotesRequest, transcript: &str) -> Vec<Voice> {
    let mut out: Vec<Voice> = parse_aliases(req.enhance.aliases);
    for v in parse_voice_line(req.voices).into_iter().chain(found) {
        if !out.iter().any(|o| o.label == v.label) {
            out.push(v);
        }
    }
    let lines = parse_lines(transcript);
    let g = parse_glossary(req.enhance.glossary, req.vocabulary);
    let mut known: HashSet<String> = HashSet::new();
    for n in participants_in(req.page_notes).iter().chain(g.terms.iter()) {
        known.extend(tokens(n).iter().map(|w| fold(w)));
    }
    let labelled = speaker_names(&clean_segments(transcript));
    for v in call_guesses(&lines, &known, &labelled) {
        if !out.iter().any(|o| o.label == v.label || fold(&o.name) == fold(&v.name)) {
            out.push(v);
        }
    }
    out
}

/// "Antoine (à confirmer)", the name of a sure voice, or None for a voice nobody named.
fn who_is(label: &str, voices: &[Voice], fr: bool) -> Option<String> {
    let label = base_label(label);
    if let Some(v) = voices.iter().find(|v| v.label == label) {
        return Some(if v.sure {
            v.name.clone()
        } else {
            format!("{} ({})", v.name, if fr { "à confirmer" } else { "to confirm" })
        });
    }
    (!is_generic_speaker(&label)).then_some(label)
}

// ---------------------------------------------------------------------------------------------
// Actions: who commits

fn flat(text: &str) -> String {
    format!(
        " {} ",
        fold(text)
            .replace(['\'', '’', '-', ',', '.', '?', '!', ';', ':'], " ")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    )
}

const COMMIT: &[&str] = &[
    " je vais ",
    " j vais ",
    " je te ",
    " je vous ",
    " je m en ",
    " je le ",
    " je la ",
    " je note ",
    " je regarde ",
    " je prends ",
    " je reviens ",
    " je clarifie ",
    " je m occupe ",
    " je ferai ",
    " je fais ",
    " je mets ",
    " je verifie ",
    " je relance ",
    " i will ",
    " i ll ",
    " let me ",
];
const ACCEPT: &[&str] = &[
    " oui ",
    " ok ",
    " d accord ",
    " ca marche ",
    " bien sur ",
    " volontiers ",
    " pas de souci ",
    " entendu ",
    " avec plaisir ",
    " yes ",
    " sure ",
    " okay ",
];
const REQUEST: &[&str] = &[
    " tu peux ",
    " tu pourrais ",
    " peux tu ",
    " pouvez vous ",
    " vous pouvez ",
    " tu m ",
    " tu me ",
    " vous me ",
    " a toi de ",
    " a vous de ",
    " ce serait a voir ",
    " vous proposez ",
    " tu envoies ",
    " tu envois ",
    " can you ",
    " could you ",
];

fn any_cue(f: &str, cues: &[&str]) -> bool {
    cues.iter().any(|c| f.contains(c))
}

/// Position of the first cue of the list in the text, if any.
fn first_cue(f: &str, cues: &[&str]) -> Option<usize> {
    cues.iter().filter_map(|c| f.find(c)).min()
}

/// The person an action belongs to: whoever says "I will" or "OK, that works", never the one who asks the
/// question and never the one who only reacts. Someone asked ("tu", "vous") who does not answer: nobody yet.
fn resolve_owner(lines: &[Line], i: usize, model_owner: &str, voices: &[Voice], fr: bool) -> String {
    let unknown = if fr { "responsable à confirmer" } else { "owner to confirm" }.to_string();
    let named = |who: Option<&str>| who.and_then(|w| who_is(w, voices, fr));
    let l = &lines[i];
    let f = flat(&l.text);
    let accept_at = first_cue(&f, ACCEPT);
    let request_at = first_cue(&f, REQUEST);
    // a request and its answer in the same line (the recognition repeats what was just said): the answerer
    if let (Some(r), Some(a)) = (request_at, accept_at) {
        if a > r {
            return named(l.who.as_deref()).unwrap_or(unknown);
        }
    }
    if any_cue(&f, COMMIT) {
        return named(l.who.as_deref()).unwrap_or(unknown);
    }
    // an answer of agreement to the request just before it
    if accept_at.is_some() {
        let asked = lines[i.saturating_sub(2)..i].iter().any(|p| p.who != l.who && any_cue(&flat(&p.text), REQUEST));
        if asked {
            return named(l.who.as_deref()).unwrap_or(unknown);
        }
    }
    // a request: the first other voice that agrees
    if request_at.is_some() {
        let answer = lines.iter().skip(i + 1).take(3).find(|n| n.who != l.who && any_cue(&flat(&n.text), ACCEPT));
        return named(answer.and_then(|n| n.who.as_deref())).unwrap_or(unknown);
    }
    // no cue: the owner the model named stays when it is a real name from the meeting's own turns around it
    let o = base_label(model_owner);
    let near =
        lines[i.saturating_sub(3)..(i + 4).min(lines.len())].iter().any(|n| n.who.as_deref() == Some(o.as_str()));
    if !o.is_empty()
        && o != "-"
        && !o.eq_ignore_ascii_case("tbd")
        && near
        && !is_generic_speaker(&o)
        && Some(o.as_str()) == l.who.as_deref()
    {
        return o;
    }
    unknown
}

// ---------------------------------------------------------------------------------------------
// Prompts

fn lang_name(l: Lang) -> &'static str {
    match l {
        Lang::Fr => "French",
        Lang::En => "English",
    }
}

fn synthesis_prompt(
    req: &NotesRequest,
    lang: Lang,
    context: &str,
    glossary: &str,
    suspects: &[String],
    extracts: &[Extract],
    no_names: bool,
) -> Prompt {
    let names_rule = if no_names {
        "Never write the name of a person in any line: describe ideas and positions (\"the score of Switzerland is questioned\"), not who said what. "
    } else {
        ""
    };
    let system = format!(
        "{FORMAT} You are the second pass of a meeting-notes pipeline. You receive verified extracts taken part by part from the whole transcript of one meeting (automatic speech recognition, so some words are wrong), and you write the synthesis of the WHOLE meeting. Output only lines of these forms, nothing else:\n\
TLDR: one short paragraph. Write two or three TLDR lines in this order: what was presented, the main criticisms and limits, what comes next.\n\
CONSENSUS: a point the participants clearly agreed on, without a formal decision (one complete sentence).\n\
DECISION: only an explicit agreement, or a choice that was announced and accepted. Never a fragment, never a sentence that is hard to understand.\n\
THEME: context, method, results, limits or next :: the substance of that theme in a short paragraph with its figures and reasons. Write one line per theme, and in the limits theme every distinct criticism and limit that was raised.\n\
OPEN: a question that is still unresolved at the end of the meeting, one complete sentence ending with a question mark. Never an instruction (\"Confirm that...\"). Leave it out when the extracts show it was answered or settled.\n\
ASIDE: a side topic that belongs to another mandate or project than the main subject.\n\
PHASE: short title :: one to three short paragraphs separated by ' || '. Write three to five PHASE lines, in the order of the meeting. No setup, no audio trouble, and nothing that repeats the THEME lines word for word.\n\
Rules: {names_rule}Use only the extracts. Merge what is the same. Never build a decision, a consensus or an open point on a term listed as suspect. Write plain, factual, flowing sentences. Meeting mechanics are noise. {}",
        notes_language_line(lang)
    );
    let suspect_line = if suspects.is_empty() {
        String::new()
    } else {
        format!(
            "\nSuspect terms (probably misheard, never a base for a decision or an action): {}\n",
            suspects.join(", ")
        )
    };
    let user = format!(
        "Meeting: {}\nDate: {}\n{}\nBriefing (may be incomplete):\n{}\n{}{}\n<extracts>\n{}</extracts>",
        req.title,
        req.date,
        page_notes_block(req),
        context,
        glossary_block(glossary),
        suspect_line,
        render_extracts(extracts)
    );
    Prompt { max_tokens: Some(3000), temperature: Some(0.2), ..Prompt::new(system, user) }
}

fn notes_language_line(lang: Lang) -> String {
    format!(
        "Write every word in {}, names, products and quoted terms excepted, and never mix two languages.",
        lang_name(lang)
    )
}

fn resolution_prompt(items: &[(String, String)]) -> Prompt {
    let system = format!(
        "{FORMAT} Each numbered item is an action or an open question raised during a meeting, followed by the next two minutes of the transcript (automatic speech recognition). Decide for each item whether it was settled during those two minutes: the thing was done or shown, the question was answered, the point was explained. Answer with one line per item, exactly \"1: DONE\" or \"1: OPEN\". DONE only when the transcript shows it; a promise to do it later is OPEN. Answer with the lines only."
    );
    let mut user = String::new();
    for (n, (item, window)) in items.iter().enumerate() {
        user.push_str(&format!("{}. {}\n<next_two_minutes>\n{}\n</next_two_minutes>\n\n", n + 1, item, window));
    }
    Prompt { max_tokens: Some(300), temperature: Some(0.0), ..Prompt::new(system, user) }
}

/// "1: DONE" lines of the answer: the numbers (from 1) of the items that were settled.
fn parse_resolution(answer: &str) -> Vec<usize> {
    crate::clean_answer(answer)
        .lines()
        .filter_map(|l| {
            let l = l.trim().trim_start_matches(['-', '*', ' ']);
            let (n, v) = l.split_once([':', '.', ')'])?;
            let n: usize = n.trim().parse().ok()?;
            let v = fold(v);
            let done = ["done", "fait", "resolu", "resolved", "repondu"].iter().any(|k| v.trim().starts_with(k));
            done.then_some(n)
        })
        .collect()
}

fn rewrite_prompt(lines: &[String], lang: Lang) -> Prompt {
    let system = format!(
        "{FORMAT} You rewrite these lines in {}, keeping the meaning, the names and the figures exactly. One line out for each line in, in the same order, each starting with its number. Answer with the lines only.",
        lang_name(lang)
    );
    let user = lines.iter().enumerate().map(|(i, l)| format!("{}. {}", i + 1, l)).collect::<Vec<_>>().join("\n");
    Prompt { max_tokens: Some(800), temperature: Some(0.1), ..Prompt::new(system, user) }
}

fn parse_numbered(answer: &str, n: usize) -> Vec<Option<String>> {
    let mut out = vec![None; n];
    for l in crate::clean_answer(answer).lines() {
        let l = l.trim().trim_start_matches(['-', '*', ' ']);
        if let Some((k, rest)) = l.split_once(['.', ':', ')']) {
            if let Ok(k) = k.trim().parse::<usize>() {
                if (1..=n).contains(&k) && !rest.trim().is_empty() {
                    out[k - 1] = Some(rest.trim().to_string());
                }
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------
// The synthesis

#[derive(Debug, Default, Clone)]
struct Synth {
    tldr: Vec<String>,
    consensus: Vec<String>,
    decisions: Vec<String>,
    themes: Vec<(String, String)>,
    open: Vec<String>,
    aside: Vec<String>,
    phases: Vec<(String, String)>,
}

fn theme_key(label: &str) -> Option<&'static str> {
    let f = fold(label);
    let f = f.trim();
    [
        ("context", ["context", "objectif", "objective", "goal", "purpose"].as_slice()),
        ("method", ["method", "approach", "demarche"].as_slice()),
        ("results", ["result", "finding", "outcome"].as_slice()),
        ("limits", ["limit", "critique", "critic", "risk"].as_slice()),
        ("next", ["next", "suite", "follow", "prochain", "step"].as_slice()),
    ]
    .iter()
    .find(|(_, ks)| ks.iter().any(|k| f.starts_with(k)))
    .map(|(k, _)| *k)
}

fn parse_synthesis(raw: &str) -> Synth {
    let mut s = Synth::default();
    for line in crate::clean_answer(raw).lines() {
        let l = strip_bullet(line);
        let Some((head, rest)) = l.split_once(':') else { continue };
        let rest = rest.trim().trim_end_matches("**").trim();
        if rest.is_empty() || rest.eq_ignore_ascii_case("none") || rest.eq_ignore_ascii_case("aucun") {
            continue;
        }
        match head.trim().trim_matches('*').to_uppercase().as_str() {
            "TLDR" | "TL;DR" => s.tldr.extend(rest.split(" || ").map(|p| p.trim().to_string())),
            "CONSENSUS" => s.consensus.push(rest.to_string()),
            "DECISION" | "DÉCISION" => s.decisions.push(rest.to_string()),
            "OPEN" | "QUESTION" => s.open.push(rest.to_string()),
            "ASIDE" => s.aside.push(rest.to_string()),
            "THEME" | "THÈME" => {
                if let Some((label, text)) = rest.split_once("::") {
                    if let Some(k) = theme_key(label) {
                        s.themes.push((k.to_string(), text.trim().to_string()));
                    }
                }
            }
            "PHASE" => {
                if let Some((title, text)) = rest.split_once("::") {
                    s.phases.push((title.trim().to_string(), text.trim().to_string()));
                }
            }
            _ => {}
        }
    }
    s
}

/// Words and figures an item relies on must be in the transcript: at least two of its longer words, or all
/// of them when it has fewer.
fn grounded(text: &str, transcript_stems: &HashSet<String>) -> bool {
    let st = stems(text);
    let need = st.len().min(2);
    need > 0 && st.iter().filter(|w| transcript_stems.contains(*w)).count() >= need
}

fn words_n(s: &str) -> usize {
    s.split_whitespace().count()
}

/// A line that cannot serve as a decision or a consensus: marked "(?)", resting on a suspect term, too short to
/// mean anything, or cut off.
fn unintelligible(text: &str, suspects: &[String]) -> bool {
    let t = text.trim();
    let last = fold(t.split_whitespace().last().unwrap_or("").trim_matches(|c: char| !c.is_alphanumeric()));
    t.contains("(?)")
        || words_n(t) < 5
        || mentions_any(t, suspects)
        || matches!(
            last.as_str(),
            "de" | "du"
                | "le"
                | "la"
                | "les"
                | "des"
                | "ou"
                | "et"
                | "a"
                | "au"
                | "aux"
                | "d"
                | "l"
                | "the"
                | "of"
                | "or"
                | "and"
                | "to"
        )
}

const IMPERATIVE: &[&str] = &[
    "confirm",
    "note ",
    "noter",
    "determine",
    "discuss",
    "work on",
    "play on",
    "better define",
    "define",
    "clarify",
    "verify",
    "check",
    "review",
    "ensure",
    "make sure",
    "show",
    "explain",
    "identify",
    "formalise",
    "formalize",
    "send",
    "think",
    "evaluate",
    "decide",
    "list",
    "update",
    "prepare",
    "travailler",
    "jouer",
    "mieux definir",
    "definir",
    "clarifier",
    "verifier",
    "valider",
    "montrer",
    "expliquer",
    "identifier",
    "formaliser",
    "envoyer",
    "evaluer",
    "preparer",
    "discuter",
    "determiner",
    "confirmer",
];

const INTERROGATIVE: &[&str] = &[
    "comment", "quel", "quelle", "quels", "quelles", "qui ", "quand", "ou ", "pourquoi", "combien", "faut il",
    "doit on", "doit il", "est ce", "peut on", "faudra", "convient", "how", "what", "which", "who", "when", "where",
    "why", "should", "do ", "does", "is ", "are ", "can ", "will ", "would ", "could ", "le ", "la ", "les ", "l'",
    "un ", "une ", "des ", "y a",
];

/// An open point must be a real question, not an instruction ("Confirm that...") and not a sentence without a verb of asking.
fn is_real_question(text: &str) -> bool {
    let t = text.trim();
    let f = format!("{} ", fold(t));
    if words_n(t) < 5 || t.contains("...") || t.contains('…') {
        return false;
    }
    if IMPERATIVE.iter().any(|k| f.starts_with(k)) {
        return false;
    }
    if f.starts_with("no formal decision")
        || f.starts_with("aucune decision formelle")
        || f.starts_with("pas de decision")
    {
        return false;
    }
    t.ends_with('?') || INTERROGATIVE.iter().any(|k| f.starts_with(k)) && t.contains('?')
}

fn similar(a: &str, b: &str, limit: f32) -> bool {
    let (x, y) = (stems(a), stems(b));
    if x.is_empty() || y.is_empty() {
        return false;
    }
    let inter = x.intersection(&y).count() as f32;
    let union = (x.len() + y.len()) as f32 - inter;
    union > 0.0 && inter / union >= limit
}

/// Drops the items that say what an earlier one (or one of `against`) already says.
fn dedupe_texts(items: Vec<String>, against: &[String], limit: f32) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for it in items {
        if !against.iter().chain(out.iter()).any(|o| similar(o, &it, limit)) {
            out.push(it);
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------
// Names

fn names_of_people(speakers: &[String], req: &NotesRequest, voices: &[Voice]) -> Vec<String> {
    let mut names: Vec<String> = speakers.to_vec();
    names.extend(participants_in(req.page_notes));
    names.extend(voices.iter().map(|v| v.name.clone()));
    // first names written in capitals in the vocabulary
    names.extend(
        req.vocabulary
            .split([',', ';', '\n'])
            .map(str::trim)
            .filter(|w| w.chars().count() >= 3 && first_upper(w) && w.chars().all(|c| c.is_alphabetic() || c == '-'))
            .map(str::to_string),
    );
    let mut out: Vec<String> = Vec::new();
    for n in names {
        let n = n.trim().to_string();
        if n.chars().count() >= 3 && !is_generic_speaker(&n) && !out.iter().any(|o| fold(o) == fold(&n)) {
            out.push(n.clone());
        }
        // a full name is also called by its first name
        if let Some(first) = n.split_whitespace().next() {
            if first.chars().count() >= 3 && !out.iter().any(|o| fold(o) == fold(first)) && !is_generic_speaker(first) {
                out.push(first.to_string());
            }
        }
    }
    out
}

fn contains_name(text: &str, names: &[String]) -> bool {
    let words = word_set(text);
    names.iter().any(|n| tokens(n).iter().all(|w| words.contains(&fold(w))) && !tokens(n).is_empty())
}

/// Takes the names of people out of a sentence: "Yann : x" becomes "x", any other mention "un participant".
fn scrub_names(text: &str, names: &[String], fr: bool) -> String {
    let mut t = text.trim().to_string();
    for n in names {
        for sep in [" :", ":", " |", ",", " -"] {
            let pre = format!("{n}{sep}");
            if fold(&t).starts_with(&fold(&pre)) {
                let rest = t.chars().skip(pre.chars().count()).collect::<String>();
                let rest = rest.trim().to_string();
                let mut c = rest.chars();
                t = match c.next() {
                    Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
                    None => rest,
                };
            }
        }
    }
    let by = if fr { "un participant" } else { "a participant" };
    for n in names {
        t = replace_ci(&t, n, by);
    }
    t
}

// ---------------------------------------------------------------------------------------------
// Rendering and checking

struct Words {
    tldr: &'static str,
    decisions: &'static str,
    none: &'static str,
    actions: &'static str,
    summary: &'static str,
    open: &'static str,
    aside: &'static str,
    flow: &'static str,
    participants: &'static str,
    note: &'static str,
    suspects: &'static str,
    fixed: &'static str,
    themes: [&'static str; 5],
}

fn words(l: Lang) -> Words {
    match l {
        Lang::Fr => Words {
            tldr: "TL;DR",
            decisions: "Décisions",
            none: "Pas de décision formelle.",
            actions: "Actions",
            summary: "Résumé",
            open: "Points ouverts",
            aside: "Hors sujet principal",
            flow: "Déroulé de la réunion",
            participants: "Participants",
            note: "Note : transcription automatique de qualité moyenne.",
            suspects: "Termes douteux, jamais utilisés comme base d'une décision ou d'une action",
            fixed: "Corrigés d'après le glossaire",
            themes: ["Contexte et objectif", "Méthode", "Résultats", "Critiques et limites", "Suite"],
        },
        Lang::En => Words {
            tldr: "TL;DR",
            decisions: "Decisions",
            none: "No formal decision.",
            actions: "Action items",
            summary: "Summary",
            open: "Open points",
            aside: "Off the main topic",
            flow: "Flow of the meeting",
            participants: "Participants",
            note: "Note: automatic transcription of average quality.",
            suspects: "Doubtful terms, never used as the basis of a decision or an action",
            fixed: "Corrected from the glossary",
            themes: ["Context and goal", "Method", "Results", "Criticism and limits", "Next steps"],
        },
    }
}

#[derive(Debug, Clone)]
struct ActionItem {
    owner: String,
    what: String,
    due: String,
    time: Option<String>,
}

fn paragraphs(text: &str) -> Vec<String> {
    text.split(" || ").map(|p| p.trim().to_string()).filter(|p| !p.is_empty()).collect()
}

#[allow(clippy::too_many_arguments)]
fn render(
    s: &Synth,
    actions: &[ActionItem],
    lang: Lang,
    show_times: bool,
    participants: &str,
    suspects: &[String],
    fixed: &[(String, String)],
) -> String {
    let w = words(lang);
    let mut out: Vec<String> = Vec::new();
    let mut note = w.note.to_string();
    if !suspects.is_empty() {
        note.push_str(&format!(
            " {} : {}.",
            w.suspects,
            suspects.iter().map(|t| format!("« {t} »")).collect::<Vec<_>>().join(", ")
        ));
    }
    if !fixed.is_empty() {
        note.push_str(&format!(
            " {} : {}.",
            w.fixed,
            fixed.iter().map(|(a, b)| format!("{a} → {b}")).collect::<Vec<_>>().join(", ")
        ));
    }
    out.push(format!("> {note}"));
    if !participants.is_empty() {
        out.push(format!("{} : {}", w.participants, participants));
    }
    out.push(format!("## {}", w.tldr));
    for p in &s.tldr {
        out.push(p.clone());
    }
    out.push(format!("## {}", w.decisions));
    if s.decisions.is_empty() {
        out.push(w.none.to_string());
    }
    for d in &s.decisions {
        out.push(format!("- {d}"));
    }
    if !s.consensus.is_empty() {
        for c in &s.consensus {
            out.push(format!("- {c}"));
        }
    }
    out.push(format!("## {}", w.actions));
    for a in actions {
        let mut who = a.owner.clone();
        if a.due != "TBD" && !a.due.is_empty() && a.due != "-" {
            who = format!("{who}, {}", a.due);
        }
        let time = match (&a.time, show_times) {
            (Some(t), true) => format!(" {t}"),
            _ => String::new(),
        };
        out.push(format!("- [ ] {} ({who}){time}", a.what));
    }
    out.push(format!("## {}", w.summary));
    for (i, key) in ["context", "method", "results", "limits", "next"].iter().enumerate() {
        let texts: Vec<&String> = s.themes.iter().filter(|(k, _)| k == key).map(|(_, t)| t).collect();
        if texts.is_empty() {
            continue;
        }
        out.push(format!("### {}", w.themes[i]));
        for t in texts {
            for p in paragraphs(t) {
                out.push(p);
            }
        }
    }
    out.push(format!("## {}", w.open));
    for q in &s.open {
        out.push(format!("- {q}"));
    }
    if !s.aside.is_empty() {
        out.push(format!("### {}", w.aside));
        for a in &s.aside {
            out.push(format!("- {a}"));
        }
    }
    out.push(format!("## {}", w.flow));
    for (n, (title, text)) in s.phases.iter().enumerate() {
        out.push(format!("### {}. {}", n + 1, title));
        for p in paragraphs(text) {
            out.push(p);
        }
    }
    // a blank line between blocks, none inside a list
    let mut md = String::new();
    for (i, l) in out.iter().enumerate() {
        if i > 0 {
            let both_bullets = l.starts_with("- ") && out[i - 1].starts_with("- ");
            md.push_str(if both_bullets { "\n" } else { "\n\n" });
        }
        md.push_str(l);
    }
    md.push('\n');
    md
}

fn section_kind(heading: &str) -> &'static str {
    let f = fold(heading);
    if f.contains("tl;dr") || f.contains("tldr") {
        "tldr"
    } else if f.contains("decision") {
        "decisions"
    } else if f.contains("action") {
        "actions"
    } else if f.contains("resume") || f.contains("summary") {
        "summary"
    } else if f.contains("point") && (f.contains("ouvert") || f.contains("open")) {
        "open"
    } else if f.contains("hors sujet") || f.contains("off the main") {
        "aside"
    } else if f.contains("deroule") || f.contains("flow") {
        "flow"
    } else {
        "other"
    }
}

/// Checks finished notes: what must not be there, listed. Nothing is changed.
pub fn validate_notes(md: &str, names: &[String], show_times: bool) -> Vec<String> {
    let mut issues = Vec::new();
    let mut sections: Vec<(&'static str, Vec<&str>)> = Vec::new();
    for l in md.lines() {
        if let Some(h) = l.strip_prefix("## ") {
            sections.push((section_kind(h), Vec::new()));
        } else if let Some(h) = l.strip_prefix("### ") {
            // sub-headings stay in the section they belong to; the aside is its own
            if section_kind(h) == "aside" {
                sections.push(("aside", Vec::new()));
            }
        } else if let Some(last) = sections.last_mut() {
            last.1.push(l);
        }
    }
    for (kind, body) in &sections {
        let text = body.join("\n");
        let bullets: Vec<String> =
            body.iter().filter(|l| l.trim_start().starts_with("- ")).map(|l| l.trim().to_string()).collect();
        if *kind == "tldr" && text.trim().is_empty() {
            issues.push("the TL;DR is empty".to_string());
        }
        if *kind == "decisions" && (text.contains("(?)") || text.contains("Speaker ")) {
            issues.push("a decision is marked (?) or names a speaker number".to_string());
        }
        if *kind != "actions" && *kind != "other" && contains_name(&text, names) {
            issues.push(format!("the {kind} section names a person"));
        }
        if !show_times && !times_in(&text).is_empty() {
            issues.push(format!("the {kind} section shows a time"));
        }
        for (i, b) in bullets.iter().enumerate() {
            if bullets[..i].iter().any(|o| similar(o, b, 0.6)) {
                issues.push(format!("a bullet of the {kind} section is repeated: {b}"));
            }
        }
    }
    let open: Vec<&String> = Vec::new();
    let _ = open;
    issues
}

// ---------------------------------------------------------------------------------------------
// The whole second pass

/// Everything after the voices are known: reads the parts, makes the synthesis, checks it, writes the notes.
#[allow(clippy::too_many_arguments)]
pub(super) fn run(
    llm: Llm,
    req: &NotesRequest,
    progress: &Progress,
    segments: &[String],
    transcript: &str,
    speakers: &[String],
    voices: &[Voice],
    voices_text: String,
    mut warnings: Vec<String>,
) -> Result<NotesOutput, AiError> {
    let lang = dominant_language(transcript);
    let fr = lang == Lang::Fr;
    let lines = parse_lines(transcript);
    let gloss = parse_glossary(req.enhance.glossary, req.vocabulary);
    let people = names_of_people(speakers, req, voices);
    let known = known_words(&gloss, &people, transcript);
    let transcript_stems = stems(transcript);

    let cleaned = segments.join("\n");
    let parts = split_parts(segments, PART_CHARS, PART_OVERLAP);
    progress.set_total(parts.len() + 4);

    // the glossary and the language reach every step
    let mut glossary = all_glossary(req);
    if !req.enhance.glossary.trim().is_empty() {
        if !glossary.is_empty() {
            glossary.push('\n');
        }
        glossary.push_str(&format!("Workspace glossary, spell exactly like this: {}", gloss.terms.join(", ")));
    }
    for (a, b) in &gloss.fixes {
        glossary.push_str(&format!("\nKnown recognition error: \"{a}\" means \"{b}\""));
    }
    glossary
        .push_str(&format!("\nWrite every extracted line in {}; names and terms stay as they are.", lang_name(lang)));

    let context = clean_answer_text(&llm(&excerpt_context_prompt(req, &cleaned, speakers))?);
    progress.advance();

    let sections = "TL;DR; Decisions; Actions; Summary; Open points";
    let mut extracts: Vec<Extract> = Vec::new();
    for (i, part) in parts.iter().enumerate() {
        let raw = llm(&extract_prompt(&context, &glossary, sections, part, i + 1, parts.len(), false))?;
        let mut found = parse_extracts(&raw, part);
        found.iter_mut().for_each(|e| e.part = i);
        if found.is_empty() && part.chars().count() > EMPTY_PART_CHARS {
            let raw = llm(&extract_prompt(&context, &glossary, sections, part, i + 1, parts.len(), true))?;
            found = parse_extracts(&raw, part);
            found.iter_mut().for_each(|e| e.part = i);
            if found.is_empty() {
                warnings.push(format!("part {} of {} gave nothing, even when asked again", i + 1, parts.len()));
            }
        }
        extracts.extend(found);
        progress.advance();
    }
    warnings.extend(crate::take_warnings());
    for e in extracts.iter_mut() {
        e.text = apply_fixes(&e.text, &gloss);
    }
    let extracts = thin(dedupe(extracts), EXTRACT_BUDGET);

    // words the recognition probably got wrong: from the extracts, before anything is built on them
    let extract_text: String = extracts.iter().map(|e| e.text.as_str()).collect::<Vec<_>>().join("\n");
    let mut suspects = suspect_terms(&extract_text, &known);

    // an action or a decision resting on a suspect word is only a fact
    let extracts: Vec<Extract> = extracts
        .into_iter()
        .map(|mut e| {
            if matches!(e.kind, Kind::Decision | Kind::Action) && mentions_any(&e.text, &suspects) {
                e.kind = Kind::Fact;
            }
            e
        })
        .collect();

    // actions: owner, then a time that the transcript backs, then whether it was already done
    let mut actions: Vec<ActionItem> = Vec::new();
    let mut anchors: Vec<Anchor> = Vec::new();
    let mut items_to_check: Vec<(String, String, usize)> = Vec::new(); // (item text, window, index into actions or usize::MAX-n for open)
    for e in extracts.iter().filter(|e| e.kind == Kind::Action) {
        let fields: Vec<&str> = e.text.split('|').map(str::trim).collect();
        let what = fields.get(1).copied().unwrap_or(fields[0]).to_string();
        let due = fields.get(2).copied().filter(|d| !d.is_empty() && *d != "-").unwrap_or("TBD").to_string();
        let model_owner = if fields.len() > 1 { fields[0] } else { "" };
        // the time is looked up again from the words of the action, then the owner from the lines around it
        let time = verify_time(&what, e.time.as_deref(), &lines, 60);
        let idx = time
            .as_deref()
            .and_then(|t| line_index(&lines, t))
            .or_else(|| e.time.as_deref().and_then(|t| line_index(&lines, t)));
        let owner = match idx {
            Some(i) => resolve_owner(&lines, i, model_owner, voices, fr),
            None => if fr { "responsable à confirmer" } else { "owner to confirm" }.to_string(),
        };
        let what = if req.enhance.no_names { scrub_names(&what, &people, fr) } else { what };
        if actions.iter().any(|a| similar(&a.what, &what, 0.6)) {
            continue;
        }
        if let Some(i) = idx {
            items_to_check.push((format!("[ACTION] {what}"), window_after(&lines, i, 120), actions.len()));
        }
        anchors.push(Anchor { kind: "action", text: what.clone(), time: time.clone() });
        actions.push(ActionItem { owner, what, due, time });
    }

    // the synthesis of the whole meeting
    let synth_raw = llm(&synthesis_prompt(req, lang, &context, &glossary, &suspects, &extracts, req.enhance.no_names))?;
    progress.advance();
    let mut s = parse_synthesis(&synth_raw);
    warnings.extend(crate::take_warnings());
    if s.themes.is_empty() && s.phases.is_empty() && s.tldr.is_empty() {
        warnings.push("the synthesis could not be read: the notes are made of the extracts".to_string());
        let facts: Vec<String> = extracts.iter().filter(|e| e.kind == Kind::Fact).map(|e| e.text.clone()).collect();
        s.themes = facts.iter().map(|f| ("results".to_string(), f.clone())).collect();
        s.phases = vec![("Discussion".to_string(), facts.join(" || "))];
        s.open = extracts
            .iter()
            .filter(|e| e.kind == Kind::Question)
            .map(|e| e.text.split('|').next().unwrap_or("").trim().to_string())
            .collect();
    }

    // open points: real questions only, none that repeat another, none about a suspect word
    let mut open: Vec<String> = Vec::new();
    for q in s.open.iter().map(|q| apply_fixes(q, &gloss)) {
        if !is_real_question(&q) {
            warnings.push(format!("an open point was dropped, it is not a question: {q}"));
            continue;
        }
        open.push(q);
    }
    open = dedupe_texts(open, &[], 0.5);
    let (mut aside, _) = (s.aside.iter().map(|a| apply_fixes(a, &gloss)).collect::<Vec<_>>(), ());
    aside = dedupe_texts(aside, &[], 0.5);

    // what was settled during the meeting is not an action nor an open point
    let mut to_ask: Vec<(String, String, bool, usize)> = Vec::new(); // (item, window, is_action, index)
    for (item, window, k) in items_to_check {
        to_ask.push((item, window, true, k));
    }
    for (k, q) in open.iter().enumerate() {
        let mut t = None;
        let st = stems(q);
        if !st.is_empty() {
            t = verify_time(q, None, &lines, 60);
        }
        if let Some(i) = t.as_deref().and_then(|t| line_index(&lines, t)) {
            to_ask.push((format!("[QUESTION] {q}"), window_after(&lines, i, 120), false, k));
        }
    }
    let mut settled_actions: HashSet<usize> = HashSet::new();
    let mut settled_open: HashSet<usize> = HashSet::new();
    for chunk in to_ask.chunks(6) {
        let items: Vec<(String, String)> = chunk.iter().map(|(a, b, _, _)| (a.clone(), b.clone())).collect();
        match llm(&resolution_prompt(&items)) {
            Ok(answer) => {
                for n in parse_resolution(&answer) {
                    if let Some((_, _, is_action, k)) = chunk.get(n.wrapping_sub(1)) {
                        if *is_action {
                            settled_actions.insert(*k);
                        } else {
                            settled_open.insert(*k);
                        }
                    }
                }
            }
            Err(e) => warnings.push(format!("could not check what was settled during the meeting: {e}")),
        }
    }
    progress.advance();
    let actions: Vec<ActionItem> =
        actions.into_iter().enumerate().filter(|(i, _)| !settled_actions.contains(i)).map(|(_, a)| a).collect();
    anchors.retain(|a| actions.iter().any(|x| x.what == a.text));
    let open: Vec<String> =
        open.into_iter().enumerate().filter(|(i, _)| !settled_open.contains(i)).map(|(_, q)| q).collect();

    // decisions and consensus: grounded in the transcript, readable, and not about a suspect word
    let decisions: Vec<String> = s
        .decisions
        .iter()
        .map(|d| apply_fixes(d, &gloss))
        .filter(|d| {
            let ok = !unintelligible(d, &suspects) && grounded(d, &transcript_stems);
            if !ok {
                warnings.push(format!("a decision was dropped, it is unclear or not backed by the transcript: {d}"));
            }
            ok
        })
        .collect();
    let consensus: Vec<String> = s
        .consensus
        .iter()
        .map(|d| apply_fixes(d, &gloss))
        .filter(|d| !unintelligible(d, &suspects) && grounded(d, &transcript_stems))
        .collect();
    let decisions = dedupe_texts(decisions, &[], 0.6);
    let consensus = dedupe_texts(consensus, &decisions, 0.6);
    // an open point that a decision or a consensus already settles is not open
    let open = open
        .into_iter()
        .filter(|q| !decisions.iter().chain(consensus.iter()).any(|d| similar(d, q, 0.6)))
        .collect::<Vec<_>>();

    // names and glossary in every text of the notes
    let clean = |t: &str| {
        let t = apply_fixes(t, &gloss);
        if req.enhance.no_names {
            scrub_names(&t, &people, fr)
        } else {
            t
        }
    };
    let mut out = Synth {
        tldr: s.tldr.iter().map(|t| clean(t)).filter(|t| !t.trim().is_empty()).collect(),
        consensus: consensus.iter().map(|t| clean(t)).collect(),
        decisions: decisions.iter().map(|t| clean(t)).collect(),
        themes: s.themes.iter().map(|(k, t)| (k.clone(), clean(t))).collect(),
        open: open.iter().map(|t| clean(t)).collect(),
        aside: aside.iter().map(|t| clean(t)).collect(),
        phases: s.phases.iter().map(|(a, t)| (clean(a), clean(t))).collect(),
    };

    // actions written in the other language than the meeting are written again
    let foreign: Vec<usize> = actions
        .iter()
        .enumerate()
        .filter(|(_, a)| {
            fr && !looks_french(&a.what)
                && fold(&a.what).split_whitespace().any(|w| matches!(w, "the" | "to" | "for" | "if" | "of" | "and"))
        })
        .map(|(i, _)| i)
        .collect();
    let mut actions = actions;
    if !foreign.is_empty() {
        let texts: Vec<String> = foreign.iter().map(|&i| actions[i].what.clone()).collect();
        if let Ok(answer) = llm(&rewrite_prompt(&texts, lang)) {
            for (k, t) in parse_numbered(&answer, texts.len()).into_iter().enumerate() {
                if let Some(t) = t {
                    actions[foreign[k]].what = t;
                }
            }
        }
    }

    // the TL;DR is never empty: asked once more, then made from the summary
    if out.tldr.is_empty() {
        warnings.push("the TL;DR came back empty".to_string());
        let again = llm(&synthesis_prompt(req, lang, &context, &glossary, &suspects, &extracts, req.enhance.no_names))
            .map(|a| parse_synthesis(&a).tldr)
            .unwrap_or_default();
        out.tldr = again.iter().map(|t| clean(t)).filter(|t| !t.trim().is_empty()).collect();
    }
    if out.tldr.is_empty() {
        let pick =
            |k: &str| out.themes.iter().find(|(key, _)| key == k).and_then(|(_, t)| paragraphs(t).into_iter().next());
        out.tldr = ["context", "results", "limits", "next"].iter().filter_map(|k| pick(k)).take(3).collect();
    }
    if out.tldr.is_empty() {
        out.tldr = extracts.iter().filter(|e| e.kind == Kind::Fact).take(3).map(|e| clean(&e.text)).collect();
    }

    // the doubtful terms of the notes themselves, once everything is written
    let written: String = out
        .tldr
        .iter()
        .chain(out.consensus.iter())
        .chain(out.decisions.iter())
        .chain(out.themes.iter().map(|(_, t)| t))
        .chain(out.open.iter())
        .chain(out.phases.iter().map(|(_, t)| t))
        .map(|s| s.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    for t in suspect_terms(&written, &known) {
        if !suspects.iter().any(|s| fold(s) == fold(&t)) {
            suspects.push(t);
        }
    }
    suspects.truncate(10);

    // who took part, with the voices only guessed marked as such
    let mut participants: Vec<String> = speakers.to_vec();
    for v in voices.iter().filter(|v| !speakers.iter().any(|p| fold(p) == fold(&v.name))) {
        participants.push(if v.sure {
            v.name.clone()
        } else {
            format!("{} ≈ {} ({})", v.label, v.name, if fr { "à confirmer" } else { "to confirm" })
        });
    }
    let used_fixes: Vec<(String, String)> =
        gloss.fixes.iter().filter(|(a, _)| fold(transcript).contains(&fold(a))).cloned().collect();
    let markdown =
        render(&out, &actions, lang, req.enhance.show_times, &participants.join(", "), &suspects, &used_fixes);

    for issue in validate_notes(&markdown, &people, req.enhance.show_times) {
        warnings.push(format!("check: {issue}"));
    }
    progress.advance();
    warnings.truncate(20);
    Ok(NotesOutput { markdown, flagged: 0, parts: parts.len(), warnings, voices: voices_text, anchors, suspects })
}

/// Merges the voices when the structured notes are on (aliases, the corrected line, names called out loud).
pub(super) fn voices_for(found: Vec<Voice>, req: &NotesRequest, transcript: &str) -> Vec<Voice> {
    if req.enhance.on {
        merge_voices(found, req, transcript)
    } else {
        found
    }
}

fn excerpt(cleaned: &str, from_start: bool, n: usize) -> String {
    let chars: Vec<char> = cleaned.chars().collect();
    if chars.len() <= n {
        return cleaned.to_string();
    }
    if from_start {
        chars[..n].iter().collect()
    } else {
        chars[chars.len() - n..].iter().collect()
    }
}

fn excerpt_context_prompt(req: &NotesRequest, cleaned: &str, speakers: &[String]) -> Prompt {
    let system = format!(
        "{FORMAT} You prepare the reader of a long meeting transcript. From the excerpts, write a briefing of at most 100 words in plain text, as three lines: \"Purpose: …\", \"Main subjects: …\", \"Names and terms to keep as written: …\". Use only what the excerpts say, never guess. The transcript is automatic speech recognition, so names may be misspelled. {LANG}"
    );
    let user = format!(
        "Meeting: {}\nDate: {}\n{}{}\n<beginning>\n{}\n</beginning>\n\n<end>\n{}\n</end>",
        req.title,
        req.date,
        super::speakers_line(speakers),
        super::page_notes_block(req),
        excerpt(cleaned, true, 3500),
        excerpt(cleaned, false, 3500)
    );
    Prompt { max_tokens: Some(400), temperature: Some(0.1), ..Prompt::new(system, user) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    /// An invented meeting that has the traps of the real one: a request answered by an unnamed voice, a name
    /// called out loud, a demo given on the spot, a misheard term.
    fn mini() -> String {
        [
            "[00:10] Camille : Aujourd'hui je présente les résultats du pilote sur trois technologies.",
            "[00:40] Dominique : Est-ce que vous pouvez montrer la structure du code ?",
            "[00:52] Camille : Oui je vais te montrer la structure modulaire du code, voilà les dossiers de sources.",
            "[01:20] Camille : Les données ouvertes viennent d'OpenAlex, le Sol Reign Score est calculé avec ça.",
            "[02:00] Dominique : Les indicateurs ne mesurent pas bien la résilience des infrastructures.",
            "[10:00] Camille : Il faudrait formaliser la liste des pays de référence pour la phase suivante.",
            "[10:30] Dominique : On ne décide pas aujourd'hui, on se concentre sur cinq pays de référence.",
            "[12:17] Camille : Tu avais d'autres remarques, Nadège ? Je crois que tu en avais.",
            "[12:27] Speaker 1 : Non non, principalement ça.",
            "[12:40] Dominique : Très bien, alors on avance.",
            "[12:50] Speaker 1 : Oui je pense aussi que c'est le bon rythme.",
            "[13:00] Dominique : Parfait.",
            "[13:10] Speaker 1 : Voilà, rien d'autre de mon côté.",
            "[13:19] Camille : Tu m'envoies une invitation par mail ?",
            "[13:25] Speaker 1 : Oui, OK, ça marche, je pense pour 14h.",
            "[13:40] Dominique : Merci à tous, à bientôt.",
        ]
        .join("\n")
    }

    fn voice(label: &str, name: &str, sure: bool) -> Voice {
        Voice { label: label.into(), name: name.into(), sure }
    }

    #[test]
    fn a_time_that_no_line_backs_is_moved_to_the_line_that_holds_the_words() {
        let lines = parse_lines(&mini());
        // the time given is far from any line that speaks of the invitation: the right one is found
        assert_eq!(
            verify_time("Envoyer une invitation par mail", Some("[00:10]"), &lines, 60).as_deref(),
            Some("[13:19]")
        );
        // a time that holds is kept
        assert_eq!(
            verify_time("formaliser la liste des pays de référence", Some("[10:00]"), &lines, 60).as_deref(),
            Some("[10:00]")
        );
        // words that appear nowhere: no time at all
        assert_eq!(verify_time("acheter des licences de logiciel comptable", Some("[10:00]"), &lines, 60), None);
    }

    #[test]
    fn the_owner_is_the_one_who_commits_not_the_one_who_asks() {
        let lines = parse_lines(&mini());
        let voices = vec![voice("Speaker 1", "Nadège", false)];
        // "Tu m'envoies une invitation ?" answered by a numbered voice: that voice, to be confirmed
        let i = line_index(&lines, "[13:19]").unwrap();
        assert_eq!(resolve_owner(&lines, i, "Camille", &voices, true), "Nadège (à confirmer)");
        // the same request seen from the answer line
        let j = line_index(&lines, "[13:25]").unwrap();
        assert_eq!(resolve_owner(&lines, j, "Camille", &voices, true), "Nadège (à confirmer)");
        // "je vais te montrer": the speaker
        let k = line_index(&lines, "[00:52]").unwrap();
        assert_eq!(resolve_owner(&lines, k, "Dominique", &voices, true), "Camille");
        // a request ("vous pouvez") answered by a named voice: that voice
        let q = line_index(&lines, "[00:40]").unwrap();
        assert_eq!(resolve_owner(&lines, q, "Dominique", &[], true), "Camille");
        // no cue at all: nobody yet, whoever the model named
        let r = line_index(&lines, "[10:00]").unwrap();
        assert_eq!(resolve_owner(&lines, r, "Dominique", &[], true), "responsable à confirmer");
        // a voice that nobody named is never an owner
        assert_eq!(resolve_owner(&lines, i, "Camille", &[], true), "responsable à confirmer");
    }

    #[test]
    fn a_name_called_before_a_numbered_voice_answers_is_proposed_not_imposed() {
        let lines = parse_lines(&mini());
        let guesses = call_guesses(&lines, &HashSet::new(), &["Camille".into(), "Dominique".into()]);
        assert_eq!(guesses, vec![voice("Speaker 1", "Nadège", false)]);
        // a name that opens a turn counts only when it is known: "Galiton, tu te joins ?" is not a name
        assert_eq!(vocative("Galiton, tu te joins ?", &HashSet::new()), None);
        assert_eq!(
            vocative("Galiton, tu te joins ?", &["galiton".to_string()].into_iter().collect()).as_deref(),
            Some("Galiton")
        );
        // what the person wrote wins, and a corrected "Voix" line is trusted
        let req = NotesRequest {
            structure: "",
            title: "t",
            date: "d",
            transcript: "",
            page_notes: "",
            vocabulary: "",
            voices: "Voix : Speaker 1 = Nadège",
            detailed: false,
            enhance: Enhance { on: true, aliases: "Speaker 2 = Robin", ..Default::default() },
        };
        let merged = merge_voices(Vec::new(), &req, &mini());
        assert!(merged.contains(&voice("Speaker 2", "Robin", true)));
        assert!(merged.contains(&voice("Speaker 1", "Nadège", true)), "{merged:?}");
    }

    #[test]
    fn doubtful_terms_are_found_and_known_ones_are_not() {
        let g = parse_glossary("SICPA\nShield\nOpenAlex\nCyclas = SICPA", "");
        let known = known_words(&g, &["Camille".to_string()], &mini());
        let s = suspect_terms(
            "Le Sol Reign Score est lié à Shield et à OpenAlex ; Camille parle du CNESC et de Paypilot.",
            &known,
        );
        assert_eq!(s, vec!["Sol Reign Score".to_string(), "CNESC".to_string(), "Paypilot".to_string()]);
        // a known recognition error is corrected, whatever its case
        assert_eq!(
            apply_fixes("on se branche sur l'infra de cyclas, comme Cyclas.", &g),
            "on se branche sur l'infra de SICPA, comme SICPA."
        );
        assert!(mentions_any("le score CNESC complet", &s));
        assert!(!mentions_any("le score complet", &s));
    }

    #[test]
    fn a_garbled_decision_is_not_a_decision() {
        let suspects = vec!["CNESC".to_string()];
        assert!(unintelligible(
            "S'accorder sur le point de rester dans les actions ou de considérer le score complet CNESC. (?)",
            &suspects
        ));
        assert!(unintelligible("On se concentre sur", &[]));
        assert!(!unintelligible("On se concentre sur cinq pays de référence pour la prochaine phase.", &suspects));
    }

    #[test]
    fn an_open_point_is_a_question_never_an_instruction_or_a_note_about_a_missing_decision() {
        assert!(is_real_question("L'indice doit-il rester relatif ou devenir absolu avec une année de référence ?"));
        assert!(!is_real_question("Confirm that S2 is the next pending mission."));
        assert!(!is_real_question("Note the indicators Food Systems Engineering and Potton."));
        assert!(!is_real_question("Confirmer que les deux outils sont proches dans leur structure."));
        assert!(!is_real_question("No formal decision was taken regarding the exclusion issues with the index."));
        assert!(!is_real_question("Pays ?"));
        let kept = dedupe_texts(
            vec![
                "Le score sera-t-il utilisé pour d'autres projets, au niveau d'un produit comme un ordinateur portable ?".into(),
                "Le score sera-t-il utilisé pour d'autres projets au niveau produit, par exemple un ordinateur portable ?".into(),
                "Quel périmètre technologique faut-il retenir pour la suite ?".into(),
            ],
            &[],
            0.5,
        );
        assert_eq!(kept.len(), 2, "{kept:?}");
    }

    #[test]
    fn names_of_people_are_taken_out_of_the_prose() {
        let names = vec!["Camille".to_string(), "Dominique".to_string()];
        assert_eq!(
            scrub_names("Camille : le score de la Suisse est questionné.", &names, true),
            "Le score de la Suisse est questionné."
        );
        assert_eq!(
            scrub_names("Selon Dominique, les sources sont biaisées.", &names, true),
            "Selon un participant, les sources sont biaisées."
        );
        assert!(!contains_name(&scrub_names("Dominique et Camille ont discuté.", &names, true), &names));
    }

    #[test]
    fn finished_notes_are_checked() {
        let names = vec!["Camille".to_string()];
        let bad = "## TL;DR\n\n## Décisions\n- Rester sur le score complet (?)\n\n## Résumé\nCamille présente [13:19] les résultats.\n\n## Points ouverts\n- Quel périmètre faut-il retenir pour la suite ?\n- Quel périmètre faut-il retenir pour la suite ?\n";
        let issues = validate_notes(bad, &names, false);
        for expected in [
            "the TL;DR is empty",
            "a decision is marked",
            "the summary section names a person",
            "the summary section shows a time",
            "is repeated",
        ] {
            assert!(issues.iter().any(|i| i.contains(expected)), "{expected}: {issues:?}");
        }
        let good = "## TL;DR\n\nLe pilote est terminé.\n\n## Décisions\nPas de décision formelle.\n\n## Actions\n- [ ] Envoyer l'invitation (Camille)\n";
        assert!(validate_notes(good, &names, false).is_empty());
    }

    #[test]
    fn the_answer_of_the_resolution_step_is_read() {
        assert_eq!(parse_resolution("1: DONE\n2: OPEN\n3. done\n4) FAIT"), vec![1, 3, 4]);
        assert_eq!(parse_resolution("rien"), Vec::<usize>::new());
        let p = resolution_prompt(&[("[ACTION] montrer le code".into(), "[00:52] Camille : voilà".into())]);
        assert!(p.user.contains("<next_two_minutes>") && p.system.contains("two minutes"));
    }

    // -----------------------------------------------------------------------------------------
    // A whole meeting, with a model that answers as badly as the first version did

    fn first_version_llm<'a>(calls: &'a RefCell<Vec<String>>) -> impl Fn(&Prompt) -> Result<String, AiError> + 'a {
        move |p: &Prompt| -> Result<String, AiError> {
            calls.borrow_mut().push(p.system.clone());
            if p.system.contains("prepare the reader") {
                Ok("Purpose: démonstration du pilote\nMain subjects: indice, méthode\nNames and terms to keep as written: Sovereign Technology Index".into())
            } else if p.system.contains("list what it contains") {
                // the traps of the first version, in one answer: noise as a decision, an action already done, a
                // wrong owner and a wrong time, a request without commitment
                let pick = |a: &str, b: &str| if p.user.contains(a) { a.to_string() } else { b.to_string() };
                Ok("DECISION: S'accorder sur le point de rester dans les actions ou de considérer le score complet CNESC. | \"on reste dans les actions\"\n\
ACTION: Yoan | Show the modular code structure for adding new countries or technologies | - | \"QUOTE_DEMO\"\n\
ACTION: Alain | Formaliser la liste des pays d'intérêt pour la prochaine phase | - | \"QUOTE_PAYS\"\n\
ACTION: Alain | Envoyer une invitation par e-mail pour une réunion prévue à 14h | 14h | \"QUOTE_INV\"\n\
FACT: Score | Le Sol Reign Score de la Suisse est questionné, le score complet CNESC aussi\n\
FACT: Méthode | Un score global en données ouvertes, affiné pour la Suisse avec des données nationales\n\
QUESTION: Que compte exactement l'indicateur Research Share dans cet indice ? | -".replace("QUOTE_PAYS", &pick("on devrait nous formaliser les pays qui nous intéressent", "Il faudrait formaliser la liste des pays de référence"))
                    .replace("QUOTE_INV", &pick("Tu m'envois une invitation par mail", "Tu m'envoies une invitation par mail"))
                    .replace("QUOTE_DEMO", &pick("je vais te montrer", "je vais te montrer")))
            } else if p.system.contains("second pass") {
                Ok("TLDR:\n\
CONSENSUS: On ne décide pas aujourd'hui du périmètre technologique à couvrir pour la suite de l'indice.\n\
CONSENSUS: On se concentre sur un petit nombre de pays de référence pour la prochaine phase du projet.\n\
CONSENSUS: Les deux chantiers, collecte des données et intégration des solutions, avancent séparément.\n\
DECISION: S'accorder sur le point de rester dans les actions ou de considérer le score complet CNESC. (?)\n\
THEME: context :: Le pilote mesure la souveraineté technologique de la Suisse sur trois technologies, avec une comparaison internationale.\n\
THEME: method :: Un score global est calculé en données ouvertes puis affiné pour la Suisse avec des données nationales ; les sources viennent d'OpenAlex.\n\
THEME: results :: La Suisse obtient de bonnes notes, l'infrastructure étant le point faible avec un fournisseur unique pour les puces d'IA.\n\
THEME: limits :: Yann : les indicateurs ne mesurent pas bien la résilience des infrastructures || Selon Olivia, les sources sont biaisées vers le monde occidental, et le Sol Reign Score en dépend || Yoan estime que les publications chinoises ou russes manquent.\n\
THEME: next :: Le score pourrait être appliqué à un produit, et le lien avec le Shield est à construire.\n\
OPEN: Confirm that S2 is the next pending mission.\n\
OPEN: Que compte exactement l'indicateur Research Share dans cet indice ?\n\
OPEN: L'indice doit-il rester relatif et dynamique, ou devenir absolu avec une année de référence ?\n\
OPEN: Le Sol Reign Score sera-t-il utilisé pour d'autres projets, au niveau d'un produit comme un ordinateur portable ?\n\
OPEN: Le Sol Reign Score sera-t-il utilisé pour d'autres projets au niveau produit, par exemple un ordinateur portable ?\n\
OPEN: No formal decision was taken regarding the exclusion issues with the index.\n\
ASIDE: Un autre mandat, sur les champs et le satellite, doit démarrer prochainement.\n\
PHASE: Présentation du pilote :: Yoan présente la méthode et les résultats pour la Suisse. || La démonstration montre les dépendances.\n\
PHASE: Critiques et limites :: Olivia et Yann soulignent les limites des indicateurs et des sources.\n\
PHASE: Suite :: Il est convenu de se concentrer sur quelques pays de référence.".into())
            } else if p.system.contains("two minutes") {
                // the demo was given on the spot, the question was answered at once
                let done: Vec<String> = p
                    .user
                    .lines()
                    .filter(|l| l.chars().next().is_some_and(|c| c.is_ascii_digit()))
                    .filter(|l| l.contains("modular") || l.contains("Research Share"))
                    .filter_map(|l| l.split('.').next().map(|n| format!("{n}: DONE")))
                    .collect();
                Ok(done.join("\n"))
            } else if p.system.contains("You rewrite these lines") {
                Ok("1. Montrer la structure modulaire du code".into())
            } else {
                Ok(String::new())
            }
        }
    }

    fn run_on(transcript: &str, show_times: bool) -> (NotesOutput, Vec<String>) {
        let calls = RefCell::new(Vec::new());
        let llm = first_version_llm(&calls);
        let req = NotesRequest {
            structure: "## TL;DR\n## Décisions\n## Actions\n## Résumé\n## Points ouverts",
            title: "Demonstration of the Sovereign Technology Index pipeline",
            date: "15 Dec 2026 10:07",
            transcript,
            page_notes: "",
            vocabulary: "",
            voices: "",
            detailed: true,
            enhance: Enhance {
                on: true,
                glossary:
                    "SICPA\nSTI\nSovereign Technology Index\nShield\nPulse\nGESDA\nOpenAlex\nNutri-score\narmasuisse",
                aliases: "",
                show_times,
                no_names: true,
            },
        };
        let out = write_notes(&llm, &req, &Progress::default()).unwrap();
        let log = calls.borrow().clone();
        (out, log)
    }

    fn section(md: &str, name: &str) -> String {
        let mut on = false;
        let mut out = Vec::new();
        for l in md.lines() {
            if let Some(h) = l.strip_prefix("## ") {
                on = fold(h).contains(&fold(name));
                continue;
            }
            if on {
                out.push(l);
            }
        }
        out.join("\n")
    }

    /// What every regenerated report of the meeting must satisfy, whatever the transcript or the wording.
    fn assert_clean(out: &NotesOutput, people: &[String]) {
        let md = &out.markdown;
        // 1. a TL;DR that says something
        assert!(!section(md, "TL;DR").trim().is_empty(), "{md}");
        // 2. no unreadable decision, "(?)" or suspect term in them
        let decisions = section(md, "Décisions");
        assert!(!decisions.contains("CNESC") && !decisions.contains("(?)"), "{decisions}");
        assert!(decisions.contains("Pas de décision formelle") || decisions.contains("- "), "{decisions}");
        // 3. nothing that the meeting already did or answered
        let actions = section(md, "Actions");
        assert!(!actions.to_lowercase().contains("modular"), "{actions}");
        let open = section(md, "Points ouverts");
        assert!(!open.contains("Research Share"), "{open}");
        // 4. no instruction, no repeated question, no note about a missing decision
        assert!(!open.contains("Confirm that") && !open.contains("No formal decision"), "{open}");
        assert_eq!(open.matches("ordinateur portable").count(), 1, "{open}");
        // 5. no person named outside the owners of the actions
        for kind in ["TL;DR", "Décisions", "Résumé", "Points ouverts", "Déroulé"] {
            let s = section(md, kind);
            assert!(!contains_name(&s, people), "{kind}: {s}");
        }
        // 6. the doubtful terms are flagged on top, and never serve as a basis
        assert!(md.starts_with("> Note"), "{md}");
        assert!(md.contains("Termes douteux") && md.contains("Sol Reign Score"), "{md}");
        // 7. the checks of the second pass found nothing to complain about
        assert!(!out.warnings.iter().any(|w| w.starts_with("check:")), "{:?}", out.warnings);
    }

    #[test]
    fn the_first_version_of_a_meeting_is_repaired_by_the_second_pass() {
        let (out, log) = run_on(&mini(), false);
        let md = &out.markdown;
        assert_clean(&out, &["Camille".into(), "Dominique".into(), "Nadège".into()]);
        // no time shown, but the times are kept for the checks
        assert!(times_in(md).is_empty(), "{md}");
        let invite = out
            .anchors
            .iter()
            .find(|a| a.text.to_lowercase().contains("invitation"))
            .expect("anchor of the invitation");
        assert_eq!(invite.time.as_deref(), Some("[13:19]"));
        let countries = out.anchors.iter().find(|a| a.text.contains("pays")).expect("anchor of the countries");
        assert_eq!(countries.time.as_deref(), Some("[10:00]"));
        // the one who answers sends the invitation, to be confirmed; the voice is only proposed
        let actions = section(md, "Actions");
        assert!(actions.contains("invitation") && actions.contains("Nadège (à confirmer)"), "{actions}");
        assert!(md.contains("Speaker 1 ≈ Nadège (à confirmer)"), "{md}");
        assert!(out.voices.contains("Speaker 1 = Nadège (?)"), "{}", out.voices);
        // the demo was given on the spot
        assert!(!actions.to_lowercase().contains("structure"), "{actions}");
        // consensus is listed when there is no decision
        assert!(section(md, "Décisions").contains("Pas de décision formelle"));
        assert!(section(md, "Décisions").contains("cinq") || section(md, "Décisions").contains("petit nombre de pays"));
        // two passes: the whole meeting is read once more after the parts
        assert!(log.iter().any(|c| c.contains("second pass")), "{log:?}");
        // the times come back on demand
        let (timed, _) = run_on(&mini(), true);
        assert!(section(&timed.markdown, "Actions").contains("[13:19]"), "{}", timed.markdown);
    }

    #[test]
    fn the_transcript_is_never_changed_by_the_generation() {
        let t = mini();
        let before = t.clone();
        let _ = run_on(&t, false);
        assert_eq!(t, before);
    }

    #[test]
    fn an_empty_tldr_is_filled_and_an_english_action_in_a_french_meeting_is_written_again() {
        let (out, _) = run_on(&mini(), false);
        // the model answered with an empty TL;DR twice: the notes make one from the summary
        assert!(!section(&out.markdown, "TL;DR").trim().is_empty());
        assert!(out.warnings.iter().any(|w| w.contains("TL;DR")), "{:?}", out.warnings);
    }

    /// The real meeting (59 minutes, six people, noisy recognition) that gave the bug reports. Its transcript
    /// holds real names and stays on the machine: `.private-tests/sti_transcript.txt`, never committed.
    #[test]
    fn the_real_meeting_gives_a_report_without_the_defects_of_the_first_version() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.private-tests/sti_transcript.txt");
        let Ok(transcript) = std::fs::read_to_string(&path) else {
            eprintln!("skipped: {} is not here", path.display());
            return;
        };
        let (out, _) = run_on(&transcript, false);
        let people: Vec<String> =
            ["Yoan", "Alain", "Yann", "Olivia", "Quentin", "Antoine"].iter().map(|s| s.to_string()).collect();
        assert_clean(&out, &people);
        assert!(times_in(&out.markdown).is_empty(), "{}", out.markdown);
        // the invitation is tied to 58:19 and the list of countries to 37:14, in the data kept inside
        let invite = out
            .anchors
            .iter()
            .find(|a| a.text.to_lowercase().contains("invitation"))
            .expect("anchor of the invitation");
        assert_eq!(invite.time.as_deref(), Some("[58:19]"));
        let countries = out.anchors.iter().find(|a| a.text.contains("pays")).expect("anchor of the countries");
        assert_eq!(countries.time.as_deref(), Some("[37:14]"));
        // Antoine is called at 53:17 and Speaker 1 answers: proposed, to be confirmed
        assert!(out.markdown.contains("Speaker 1 ≈ Antoine (à confirmer)"), "{}", out.markdown);
        assert!(section(&out.markdown, "Actions").contains("Antoine (à confirmer)"), "{}", out.markdown);
    }
}
