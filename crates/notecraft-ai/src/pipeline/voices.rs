//! Who speaks: voice labels, the people invited, and the names the notes give them.

use super::*;

/// One "Speaker N" and the participant it was taken for.
#[derive(Debug, Clone, PartialEq)]
pub struct Voice {
    pub label: String,
    pub name: String,
    pub sure: bool,
}

pub(super) fn is_numbered_voice(label: &str) -> bool {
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
pub(super) fn match_participant(text: &str, participants: &[String]) -> Option<String> {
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
pub(super) const VOICE_CHARS: usize = 14_000;

pub(super) fn identify_prompt(transcript: &str, participants: &[String]) -> Prompt {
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

pub(super) fn is_participants_line(l: &str) -> bool {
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
pub(super) fn turn_around(item: &str) -> String {
    match item.split_once(',') {
        Some((last, first)) if !first.contains(',') && !last.trim().is_empty() && !first.trim().is_empty() => {
            format!("{} {}", first.trim(), last.trim())
        }
        _ => item.to_string(),
    }
}

/// The words an invitation puts next to a name: the role, the answer. Never a person.
pub(super) fn is_role_label(name: &str) -> bool {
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
pub(super) fn is_room(name: &str) -> bool {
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
