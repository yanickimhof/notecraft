//! Real names for the numbered speakers of a transcript ("Speaker 2" -> "Thomas"), guessed from what is said:
//! someone who introduces themselves, or who is called by name just before they speak. Only suggestions: the
//! person confirms each one with a click.

use std::collections::HashMap;

/// A speaker label made of a word and a number ("Speaker 2", "Interlocuteur 3"): one to give a name to.
pub fn is_numbered(label: &str) -> bool {
    label.rsplit_once(' ').is_some_and(|(_, n)| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
}

/// Words that look like names but are not.
const NOT_NAMES: &[&str] = &[
    "Bonjour", "Merci", "Oui", "Non", "Alors", "Voilà", "Okay", "Hello", "Thanks", "Thank", "Yes", "Well", "Sorry",
    "Pardon", "Excuse", "Monsieur", "Madame", "Everyone", "Tout", "Tous", "Toutes", "Allô", "Bien", "Super",
];

fn name_at(word: Option<&str>) -> Option<String> {
    let w = word?.trim_matches(|c: char| !c.is_alphanumeric() && c != '-');
    let ok = w.chars().count() >= 3
        && w.chars().next().is_some_and(char::is_uppercase)
        && w.chars().all(|c| c.is_alphabetic() || c == '-')
        && !NOT_NAMES.contains(&w);
    ok.then(|| w.to_string())
}

/// The name someone gives for themselves in a line: "je suis Thomas", "je m'appelle Thomas", "I'm Thomas",
/// "my name is Thomas", "this is Thomas", "c'est Thomas".
fn self_named(text: &str) -> Option<String> {
    let lower = text.to_lowercase();
    for cue in ["je m'appelle ", "je suis ", "moi c'est ", "c'est ", "my name is ", "i'm ", "i am ", "this is "] {
        if let Some(i) = lower.find(cue) {
            // the same place in the original text, to keep the capital letter
            let rest = text.get(i + cue.len()..)?;
            if let Some(n) = name_at(rest.split_whitespace().next()) {
                return Some(n);
            }
        }
    }
    None
}

/// The name someone is called by in a line: "..., Thomas ?" at the end, "Thomas, ..." at the start, or "merci
/// Thomas" (then it is the one who just spoke).
fn called(text: &str) -> (Option<String>, Option<String>) {
    let words: Vec<&str> = text.split_whitespace().filter(|w| w.chars().any(char::is_alphanumeric)).collect();
    let next = words
        .last()
        .filter(|_| words.len() >= 2 && words[words.len() - 2].ends_with(','))
        .and_then(|w| name_at(Some(w)))
        .or_else(|| words.first().filter(|w| w.ends_with(',')).and_then(|w| name_at(Some(w))));
    let lower = text.to_lowercase();
    let previous = ["merci ", "thanks ", "thank you "]
        .iter()
        .find_map(|cue| lower.starts_with(cue).then(|| text.get(cue.len()..)).flatten())
        .and_then(|rest| name_at(rest.split_whitespace().next()));
    (next, previous)
}

/// Suggested names for the numbered speakers of `lines` ("[mm:ss] Speaker : text"), best first, one name per
/// speaker and one speaker per name. `known` are names written on the page (attendees): they count double.
pub fn suggest(lines: &[String], known: &[String]) -> Vec<(String, String)> {
    let turns: Vec<(&str, &str)> = lines
        .iter()
        .filter_map(|l| crate::transcribe::split_time(l).1.split_once(" : "))
        .filter(|(who, _)| who.chars().count() <= 40)
        .collect();
    let mut votes: HashMap<(String, String), u32> = HashMap::new();
    let weight = |name: &str| if known.iter().any(|k| k.eq_ignore_ascii_case(name)) { 2 } else { 1 };
    let mut vote = |who: &str, name: String, w: u32| {
        if is_numbered(who) {
            *votes.entry((who.to_string(), name)).or_insert(0) += w;
        }
    };
    for (i, (who, text)) in turns.iter().enumerate() {
        if let Some(n) = self_named(text) {
            let w = 3 * weight(&n);
            vote(who, n, w);
        }
        let (next, previous) = called(text);
        if let (Some(n), Some((other, _))) = (next, turns.get(i + 1)) {
            if other != who {
                let w = weight(&n);
                vote(other, n, w);
            }
        }
        if let (Some(n), Some(j)) = (previous, i.checked_sub(1)) {
            if turns[j].0 != *who {
                let w = weight(&n);
                vote(turns[j].0, n, w);
            }
        }
    }
    // names already used by a speaker that is not numbered (someone renamed) are taken
    let taken: Vec<&str> = turns.iter().map(|t| t.0).filter(|w| !is_numbered(w)).collect();
    let mut ranked: Vec<((String, String), u32)> = votes.into_iter().filter(|(_, v)| *v >= 2).collect();
    ranked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let mut out: Vec<(String, String)> = Vec::new();
    for ((who, name), _) in ranked {
        let used = out.iter().any(|(w, n)| *w == who || n.eq_ignore_ascii_case(&name))
            || taken.iter().any(|t| t.eq_ignore_ascii_case(&name));
        if !used {
            out.push((who, name));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn a_speaker_who_introduces_themselves_gets_their_name() {
        let t = lines(&["[00:01] Speaker 1 : Bonjour, je suis Amélie, je gère le budget.", "[00:05] Me : Merci."]);
        assert_eq!(suggest(&t, &[]), vec![("Speaker 1".to_string(), "Amélie".to_string())]);
    }

    #[test]
    fn a_name_called_before_a_turn_or_thanked_after_it_points_to_that_speaker() {
        let t = lines(&[
            "[00:01] Me : On passe au planning, Thomas ?",
            "[00:04] Speaker 2 : Oui, on livre vendredi.",
            "[00:09] Me : Merci Thomas, c'est clair.",
            "[00:12] Speaker 3 : Bien.",
        ]);
        assert_eq!(suggest(&t, &[]), vec![("Speaker 2".to_string(), "Thomas".to_string())]);
        // one hint alone is too weak, unless the name is written on the page
        let once = lines(&["[00:01] Me : Thomas, tu as vu ?", "[00:04] Speaker 2 : Oui."]);
        assert!(suggest(&once, &[]).is_empty());
        assert_eq!(suggest(&once, &["Thomas".to_string()]).len(), 1);
    }

    #[test]
    fn named_speakers_and_common_words_are_never_suggested() {
        assert!(is_numbered("Interlocuteur 12") && !is_numbered("Me") && !is_numbered("Thomas"));
        let t = lines(&["[00:01] Speaker 1 : Je suis Bonjour, je suis d'accord.", "[00:02] Thomas : je suis Thomas"]);
        assert!(suggest(&t, &[]).is_empty());
    }
}
