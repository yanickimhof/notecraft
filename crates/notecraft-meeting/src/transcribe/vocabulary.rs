//! The person's vocabulary: the words Whisper is hinted with and the corrections applied to its text.

/// Lower case without accents, letters and digits only: how two spellings are compared.
pub(super) fn plain(word: &str) -> String {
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

pub(super) fn edits(a: &str, b: &str) -> usize {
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
pub(super) const MAX_PROMPT_CHARS: usize = 500;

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

pub(super) fn words_of(text: &str) -> Vec<String> {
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
