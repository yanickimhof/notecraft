//! Checks made by code on the notes a model wrote, because a prompt cannot guarantee them: an action has a
//! fixed shape and an owner only when the transcript names one, a decision or an action must come from
//! something that was said, and a fact stands in one section only.

use super::*;

/// What was said in the transcript, without the times and the names of the speakers.
fn said(transcript: &str) -> Vec<&str> {
    transcript.lines().map(str::trim).filter(|l| !l.is_empty()).map(|l| split_speaker(l).1).collect()
}

fn is_tbd(s: &str) -> bool {
    matches!(fold(s.trim().trim_matches('*')).as_str(), "tbd" | "-" | "non attribue" | "unassigned" | "a definir" | "")
}

/// "Action (Owner, due)" at the end of a line, the older shape: the owner and the due date.
fn bracketed(body: &str) -> Option<(String, String, String)> {
    let body = body.trim_end();
    let inner_end = body.strip_suffix(')')?;
    let open = inner_end.rfind('(')?;
    let inner = &inner_end[open + 1..];
    let (owner, due) = inner.split_once(',')?;
    if due.contains(',') {
        return None;
    }
    Some((body[..open].trim().to_string(), owner.trim().to_string(), due.trim().to_string()))
}

/// Every action as `- [ ] Action — Owner|TBD — Due|TBD`. The owner stays only when a word of the name is
/// said in the transcript (never just a speaker label): a person who was not named is not given the task.
pub fn normalise_actions(notes: &str, transcript: &str) -> String {
    let said_text = fold(&said(transcript).join(" "));
    let named = |owner: &str| {
        let words: Vec<String> = owner.split_whitespace().map(fold).filter(|w| w.chars().count() >= 3).collect();
        !words.is_empty() && words.iter().any(|w| said_text.contains(w.as_str()))
    };
    let mut out: Vec<String> = Vec::new();
    for line in notes.lines() {
        let Some(at) = line.find("- [ ] ").or_else(|| line.find("- [x] ")) else {
            out.push(line.to_string());
            continue;
        };
        let (head, body) = (&line[..at + 6], line[at + 6..].trim());
        let (action, owner, due) = if let Some((a, o, d)) = bracketed(body) {
            (a, o, d)
        } else {
            let parts: Vec<&str> = body.split(" \u{2014} ").map(str::trim).collect();
            match parts.as_slice() {
                // "Unassigned — Jean — do the thing": the label came first
                [label, owner, rest @ ..] if is_tbd(label) && !rest.is_empty() => {
                    (rest.join(" \u{2014} "), owner.to_string(), "TBD".to_string())
                }
                [action] => (action.to_string(), "TBD".to_string(), "TBD".to_string()),
                [action, owner] => (action.to_string(), owner.to_string(), "TBD".to_string()),
                [action, owner, due, ..] => (action.to_string(), owner.to_string(), due.to_string()),
                [] => (String::new(), "TBD".to_string(), "TBD".to_string()),
            }
        };
        let owner =
            if is_tbd(&owner) || !named(&owner) { "TBD".to_string() } else { owner.trim_matches('*').to_string() };
        let due = if is_tbd(&due) { "TBD".to_string() } else { due };
        out.push(format!("{head}{action} \u{2014} {owner} \u{2014} {due}"));
    }
    keep_end(notes, out.join("\n"))
}

fn keep_end(original: &str, mut s: String) -> String {
    if original.ends_with('\n') {
        s.push('\n');
    }
    s
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Rank {
    Decisions,
    Actions,
    Open,
    Summary,
}

/// The kind of a section by its heading; sections that are none of these (participants, next meeting...) are left alone.
fn rank_of(heading: &str) -> Option<Rank> {
    let h = fold(heading.trim_start_matches('#').trim());
    let has = |ks: &[&str]| ks.iter().any(|k| h.contains(k));
    if has(&["decision"]) {
        Some(Rank::Decisions)
    } else if has(&["action"]) {
        Some(Rank::Actions)
    } else if has(&["open", "ouvert", "question", "a clarifier"]) {
        Some(Rank::Open)
    } else if has(&["summary", "resume", "tl;dr", "tldr", "synthese", "key point", "points cles"]) {
        Some(Rank::Summary)
    } else {
        None
    }
}

fn bullet_text(line: &str) -> Option<&str> {
    let t = line.trim_start();
    let t = t.strip_prefix("- ")?;
    Some(t.strip_prefix("[ ] ").or_else(|| t.strip_prefix("[x] ")).unwrap_or(t))
}

fn overlap(a: &HashSet<String>, b: &HashSet<String>) -> f32 {
    let smaller = a.len().min(b.len());
    if smaller < 3 {
        return 0.0;
    }
    a.intersection(b).count() as f32 / smaller as f32
}

/// A fact stands in one section only: a bullet that says what a bullet of a section of higher priority already
/// says (Decisions, then Actions, then Open points, then Summary) is dropped from the lower one.
pub fn dedupe_sections(notes: &str) -> String {
    let lines: Vec<&str> = notes.lines().collect();
    let mut rank: Option<Rank> = None;
    let mut seen: Vec<(Rank, HashSet<String>)> = Vec::new();
    // pass 1: the words of every bullet, by section
    let mut sections: Vec<Option<Rank>> = Vec::with_capacity(lines.len());
    for l in &lines {
        if l.starts_with('#') {
            rank = rank_of(l);
        }
        sections.push(rank);
        if let (Some(r), Some(t)) = (rank, bullet_text(l)) {
            seen.push((r, long_words(t)));
        }
    }
    let mut out: Vec<&str> = Vec::new();
    for (i, l) in lines.iter().enumerate() {
        if let (Some(r), Some(t)) = (sections[i], bullet_text(l)) {
            let mine = long_words(t);
            let echoed = seen.iter().any(|(r2, w)| *r2 < r && overlap(&mine, w) >= 0.7);
            if echoed {
                continue;
            }
        }
        out.push(l);
    }
    keep_end(notes, out.join("\n"))
}

/// Marks "(?)" on a decision or an action whose words are found in no part of the transcript: the model made
/// it up, or took it from somewhere else. Returns the notes and how many lines were marked.
pub fn flag_ungrounded(notes: &str, transcript: &str) -> (String, usize) {
    let lines: Vec<String> = said(transcript).iter().map(|s| s.to_string()).collect();
    let windows: Vec<HashSet<String>> = lines
        .iter()
        .enumerate()
        .map(|(i, l)| {
            let mut w = long_words(l);
            if let Some(next) = lines.get(i + 1) {
                w.extend(long_words(next));
            }
            w
        })
        .collect();
    let mut rank: Option<Rank> = None;
    let mut flagged = 0;
    let mut out: Vec<String> = Vec::new();
    for l in notes.lines() {
        if l.starts_with('#') {
            rank = rank_of(l);
        }
        let checked = matches!(rank, Some(Rank::Decisions | Rank::Actions));
        if let (true, Some(t)) = (checked, bullet_text(l)) {
            // the owner and the due date are not what was said
            let core = t.split(" \u{2014} ").next().unwrap_or(t);
            let mine = long_words(core);
            if mine.len() >= 3 && !l.contains("(?)") {
                let best = windows
                    .iter()
                    .map(|w| mine.iter().filter(|x| w.contains(*x)).count() as f32 / mine.len() as f32)
                    .fold(0.0, f32::max);
                if best < 0.4 {
                    flagged += 1;
                    out.push(format!("{} (?)", l.trim_end()));
                    continue;
                }
            }
        }
        out.push(l.to_string());
    }
    (keep_end(notes, out.join("\n")), flagged)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TRANSCRIPT: &str = "Speaker 1 : On part sur la solution B pour le pilote de Cadiz.\n\
        Speaker 2 : Marc, tu peux envoyer le contrat avant vendredi ?\n\
        Speaker 3 : D'accord, je l'envoie.";

    #[test]
    fn an_action_has_one_shape_and_an_owner_only_when_named() {
        let notes = "## Actions\n- [ ] Envoyer le contrat (Marc, vendredi)\n- [ ] Préparer le budget — Paul — 12 janvier\n- [ ] Relire le plan\n- [ ] Non attribué — Luc — Appeler Cadiz";
        let out = normalise_actions(notes, TRANSCRIPT);
        let l: Vec<&str> = out.lines().collect();
        assert_eq!(l[1], "- [ ] Envoyer le contrat \u{2014} Marc \u{2014} vendredi");
        assert_eq!(l[2], "- [ ] Préparer le budget \u{2014} TBD \u{2014} 12 janvier", "Paul is never named");
        assert_eq!(l[3], "- [ ] Relire le plan \u{2014} TBD \u{2014} TBD");
        assert_eq!(l[4], "- [ ] Appeler Cadiz \u{2014} TBD \u{2014} TBD", "Luc is never named, the label is gone");
    }

    #[test]
    fn a_fact_stays_in_the_section_of_highest_priority() {
        let notes = "## Summary\n- La solution B est retenue pour le pilote de Cadiz.\n- Le budget est discuté.\n\n## Decisions\n- Solution B retenue pour le pilote de Cadiz.\n\n## Next meeting\n- Solution B retenue pour le pilote de Cadiz.";
        let out = dedupe_sections(notes);
        assert!(!out.contains("La solution B est retenue"), "{out}");
        assert!(out.contains("Le budget est discuté"));
        assert!(out.matches("Solution B retenue").count() == 2, "decisions and the next meeting keep theirs");
    }

    #[test]
    fn what_nobody_said_is_marked() {
        let notes = "## Decisions\n- On part sur la solution B pour le pilote.\n- Prioriser le pilotage au Brésil avant janvier.\n\n## Summary\n- Prioriser le pilotage au Brésil avant janvier.";
        let (out, n) = flag_ungrounded(notes, TRANSCRIPT);
        assert_eq!(n, 1);
        assert!(out.contains("Brésil avant janvier. (?)"));
        assert!(!out.contains("solution B pour le pilote. (?)"));
        assert_eq!(out.matches("(?)").count(), 1, "the summary is not checked here");
    }

    // ---- a made-up meeting with the traps of a real one (no real content, no real people)

    const INVITED: &str = "Participants: Valmont, Camille <c.valmont@example.test>; Required; Brandt, Lucas; Resource; XX CR 101 - VC; Okafor, Nina; Optional; Serrano, Hugo; Lindqvist, Maja";
    const MEETING: &str = "[00:10] Camille Valmont : Bonjour à tous, on commence par le point sur Surelio.\n\
        [00:40] Camille Valmont : Le pilote de 2024 a bien fonctionné, on en parle pour mémoire.\n\
        [01:30] Lucas Brandt : Pour la livraison de Surelio, on part sur la solution B.\n\
        [02:10] Nina Okafor : D'accord pour la solution B, Lucas peut envoyer le contrat avant vendredi.\n\
        [02:50] Lucas Brandt : Je l'envoie. Qui s'occupe du budget ? Personne n'est désigné pour l'instant.\n\
        [03:30] Hugo Serrano : Il faudra revoir la réglementation EUDR, la date n'est pas fixée.\n\
        [04:10] Maja Lindqvist : La prochaine réunion aura lieu le 12 janvier.";

    #[test]
    fn the_made_up_meeting_comes_out_clean_whatever_the_model_wrote() {
        // what a careless model writes: an invented person and country, a task given to someone nobody named,
        // a past event as a decision, the same fact twice, a time
        let bad = "## Participants\n- Camille Valmont\n\n## TL;DR\n- Solution B retenue pour la livraison de Surelio.\n\n## Decisions\n- Solution B retenue pour la livraison de Surelio.\n- Prioriser le pilote de 2024 en Zambie.\n\n## Actions\n- [ ] Envoyer le contrat — Lucas Brandt — vendredi\n- [ ] Préparer le budget (Antoine, 12 janvier 2026)\n\n## Open points\n- Revoir la réglementation EUDR [01:30]\n- Solution B retenue pour la livraison de Surelio.\n\n## Next meeting\n- 12 janvier 2027";
        let llm = |_: &Prompt| -> Result<String, AiError> { Ok(bad.to_string()) };
        let req = NotesRequest {
            structure: "## Participants\n## TL;DR\n## Decisions\n## Actions\n## Open points\n## Next meeting",
            title: "Point Surelio",
            date: "17 Dec 2026",
            transcript: MEETING,
            page_notes: INVITED,
            vocabulary: "Elio, Helio → Surelio",
            voices: "",
            detailed: false,
        };
        let out = write_notes_with(&llm, &req, &Progress::default(), LOCAL_SINGLE_PASS_CHARS).unwrap().markdown;
        // the participants are the five invited people, in full, with no role label and no room
        for who in ["Camille Valmont", "Lucas Brandt", "Nina Okafor", "Hugo Serrano", "Maja Lindqvist"] {
            assert!(out.contains(who), "{who} is missing:\n{out}");
        }
        assert!(!out.contains("Required") && !out.contains("VC") && !out.contains("Resource"), "{out}");
        // nothing invented stays unmarked
        assert!(out.lines().filter(|l| l.contains("Zambie")).all(|l| l.contains("(?)")), "{out}");
        assert!(out.lines().filter(|l| l.contains("Antoine")).all(|l| l.contains("(?)") || l.contains("TBD")), "{out}");
        // an action is given to someone only when the transcript names that person
        assert!(out.contains("Envoyer le contrat \u{2014} Lucas Brandt \u{2014} vendredi"), "{out}");
        assert!(out.contains("Préparer le budget \u{2014} TBD"), "{out}");
        // a fact is in one section
        assert_eq!(out.matches("Solution B retenue pour la livraison").count(), 1, "{out}");
        // no time in notes whose template asks for none
        assert!(!out.contains("[01:30]"), "{out}");
        // the glossary spelling is the one used
        assert!(!out.contains("Elio") && !out.contains("Helio"), "{out}");
    }
}
