//! What the notes are made of: facts read from the model's answer (decisions, actions, questions), checked against the transcript.

use super::*;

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

pub(super) fn strip_bullet(l: &str) -> &str {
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
pub(super) const DECISION_CUES: &[&str] = &[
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
pub(super) const ACTION_CUES: &[&str] = &[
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

pub(super) fn has_cue(quote: &str, cues: &[&str]) -> bool {
    let q = format!(" {} ", fold(quote).replace(['\'', '-', ',', '.'], " "));
    cues.iter().any(|c| q.contains(c))
}

/// An open question is a sentence that can be read alone: not cut short, not a scrap of the transcript.
pub(super) fn is_clear_question(text: &str) -> bool {
    let first = text.split('|').next().unwrap_or("").trim();
    first.split_whitespace().count() >= 5 && !first.contains("...") && !first.contains('…')
}

/// The line of the part that holds the words of an item the best, when at least two of its longer words are there.
pub(super) fn best_line(text: &str, part_lines: &[HashSet<String>]) -> Option<usize> {
    let words: HashSet<String> = tokens(text).iter().map(|t| fold(t)).filter(|t| t.chars().count() >= 4).collect();
    let (i, n) = part_lines
        .iter()
        .enumerate()
        .map(|(i, l)| (i, words.iter().filter(|w| l.contains(*w)).count()))
        .max_by_key(|(_, n)| *n)?;
    (n >= 2).then_some(i)
}

/// "what | when | \"quote\"" into ("what | when", Some("quote")).
pub(super) fn split_quote(text: &str) -> (String, Option<String>) {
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
pub(super) fn quote_line(quote: &str, part_lines: &[HashSet<String>]) -> Option<usize> {
    let words: HashSet<String> = tokens(quote).iter().map(|t| fold(t)).filter(|t| t.chars().count() >= 2).collect();
    if words.len() < 3 {
        return None;
    }
    part_lines.iter().position(|l| words.iter().filter(|w| l.contains(*w)).count() * 100 >= words.len() * 85)
}

/// "who | what | when": the owner must be somebody named in the part, else TBD.
pub(super) fn ground_owner(text: &str, part_words: &HashSet<String>) -> String {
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

pub(super) fn tokens(s: &str) -> Vec<String> {
    s.split(|c: char| !c.is_alphanumeric() && c != '\'' && c != '’' && c != '-')
        .filter(|w| !w.is_empty())
        .map(|w| w.trim_matches(['\'', '’', '-']).to_string())
        .filter(|w| !w.is_empty())
        .collect()
}

pub(super) fn word_set(s: &str) -> HashSet<String> {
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
pub(super) fn numbers_in(s: &str) -> Vec<String> {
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

pub(super) fn number_set(s: &str) -> HashSet<String> {
    numbers_in(s).into_iter().collect()
}

/// Whether the text holds a number above 31 that the source does not have (small numbers are often spoken as words).
pub(super) fn unsupported_numbers(text: &str, source_numbers: &HashSet<String>) -> bool {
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
