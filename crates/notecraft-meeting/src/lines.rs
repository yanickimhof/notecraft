//! The lines of a transcript put in the order of the recording, and cleaned of what two tracks heard twice.
//!
//! Lines arrive in the order the two tracks were transcribed, not in the order things were said: the
//! microphone lines are held back to check for echo, and each track is read on its own. At the end of the
//! meeting (and after "transcribe again") the lines are sorted by their time tag, and a stretch heard on both
//! tracks (a colleague's microphone repeating a voice, a room speaker playing the call) is kept once.

use crate::transcribe::{echo_words, split_time};

/// Two copies of the same words are looked for within this many seconds.
pub const DOUBLE_WINDOW: f32 = 2.0;
/// A long sentence is looked for further apart: the two tracks can drift by a few seconds.
pub const LONG_WINDOW: f32 = 8.0;
/// Words (of three letters or more) from which a sentence is long.
const LONG_WORDS: usize = 6;
/// Share of the shorter line's words found in the other line from which they are the same stretch.
pub const DOUBLE_SHARE: f32 = 0.6;

/// Seconds into the recording of a line ("[12:31]" or "[1:12:31]"); `None` for a line without a time tag.
pub fn line_secs(line: &str) -> Option<f32> {
    let tag = split_time(line).0?;
    let inner = tag.trim_start_matches('[').trim_end_matches(']');
    let mut secs = 0u32;
    for p in inner.split(':') {
        secs = secs * 60 + p.parse::<u32>().ok()?;
    }
    Some(secs as f32)
}

/// The lines in the order of the recording. A line without a time tag stays after the line before it.
pub fn in_order(lines: Vec<String>) -> Vec<String> {
    let mut at = 0f32;
    let mut keyed: Vec<(f32, usize, String)> = Vec::with_capacity(lines.len());
    for (i, l) in lines.into_iter().enumerate() {
        if let Some(s) = line_secs(&l) {
            at = s;
        }
        keyed.push((at, i, l));
    }
    keyed.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    keyed.into_iter().map(|k| k.2).collect()
}

/// Where `line` goes among `lines` (already in order): after the last one said before it or at the same
/// time. Used while the meeting is recorded, when the tracks deliver their lines one after the other.
pub fn place_of(lines: &[&str], line: &str) -> usize {
    let Some(at) = line_secs(line) else { return lines.len() };
    let later = lines.iter().rposition(|l| line_secs(l).is_some_and(|s| s <= at));
    match later {
        Some(i) => {
            // lines without a time stay with the line before them
            let mut k = i + 1;
            while k < lines.len() && line_secs(lines[k]).is_none() {
                k += 1;
            }
            k
        }
        None => lines.iter().position(|l| line_secs(l).is_some()).unwrap_or(lines.len()),
    }
}

/// The words of a line, without its time and its speaker.
fn said(line: &str) -> &str {
    let rest = split_time(line).1;
    rest.split_once(" : ").map_or(rest, |x| x.1)
}

fn speaker_of(line: &str) -> &str {
    split_time(line).1.split_once(" : ").map_or("", |x| x.0.trim())
}

/// Whether two lines say the same thing: at least `DOUBLE_SHARE` of the shorter one's words are in the other.
fn same_words(a: &str, b: &str) -> bool {
    let (wa, wb) = (echo_words(said(a)), echo_words(said(b)));
    let (short, long) = if wa.len() <= wb.len() { (&wa, &wb) } else { (&wb, &wa) };
    // "Yes, parfaitement" under two names: two words are enough when they are exactly the same
    if short.len() == 2 {
        return wa == wb && speaker_of(a) != speaker_of(b);
    }
    if short.len() < 3 {
        return false;
    }
    let found = short.iter().filter(|w| long.contains(w)).count();
    found as f32 / short.len() as f32 >= DOUBLE_SHARE
}

/// Keeps one version of a stretch heard on two tracks. The person recording (`me`) wins, then the longer
/// text. `lines` must be in order. Returns the lines and how many were dropped.
pub fn without_doubles(lines: Vec<String>, me: &str) -> (Vec<String>, usize) {
    let times: Vec<Option<f32>> = lines.iter().map(|l| line_secs(l)).collect();
    let mut gone = vec![false; lines.len()];
    for j in 1..lines.len() {
        let Some(tj) = times[j] else { continue };
        for i in (0..j).rev() {
            let Some(ti) = times[i] else { continue };
            let apart = tj - ti;
            if apart > LONG_WINDOW {
                break;
            }
            let long = |k: usize| echo_words(said(&lines[k])).len() >= LONG_WORDS;
            if apart > DOUBLE_WINDOW && !(long(i) && long(j)) {
                continue;
            }
            if gone[i] || gone[j] || !same_words(&lines[i], &lines[j]) {
                continue;
            }
            let (si, sj) = (speaker_of(&lines[i]), speaker_of(&lines[j]));
            let drop_i = match (si == me, sj == me) {
                (true, false) => false,
                (false, true) => true,
                _ => echo_words(said(&lines[i])).len() < echo_words(said(&lines[j])).len(),
            };
            gone[if drop_i { i } else { j }] = true;
        }
    }
    let n = gone.iter().filter(|g| **g).count();
    let kept = lines.into_iter().zip(gone).filter(|(_, g)| !g).map(|(l, _)| l).collect();
    (kept, n)
}

/// Gives each voice number its final identity once the meeting is over: `map[old]` is the new number, or
/// `None` for the person recording (`me`). Lines of other labels, and numbers outside the map, are left alone.
pub fn apply_speakers(lines: Vec<String>, others: &str, me: &str, map: &[Option<usize>]) -> Vec<String> {
    if map.is_empty() {
        return lines;
    }
    lines
        .into_iter()
        .map(|line| {
            let (tag, rest) = split_time(&line);
            let Some((who, text)) = rest.split_once(" : ") else { return line.clone() };
            let Some(n) = who.strip_prefix(others).and_then(|n| n.trim().parse::<usize>().ok()) else {
                return line.clone();
            };
            let Some(new) = n.checked_sub(1).and_then(|i| map.get(i)) else { return line.clone() };
            let label = match new {
                None => me.to_string(),
                Some(m) => format!("{others} {}", m + 1),
            };
            match tag {
                Some(t) => format!("{t} {label} : {text}"),
                None => format!("{label} : {text}"),
            }
        })
        .collect()
}

/// Seconds between the starts of two lines of one voice up to which they are one turn of speech.
pub const SAME_TURN: f32 = 20.0;

/// Neighbouring lines of the same voice become one turn of speech (the start time of the first stays).
pub fn join_turns(lines: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::with_capacity(lines.len());
    for line in lines {
        let who = speaker_of(&line).to_string();
        let joined = match out.last_mut() {
            Some(prev) if !who.is_empty() && speaker_of(prev) == who => {
                let close = match (line_secs(prev), line_secs(&line)) {
                    (Some(a), Some(b)) => b - a <= SAME_TURN,
                    _ => false,
                };
                if close {
                    if let Some((_, text)) = split_time(&line).1.split_once(" : ") {
                        prev.push(' ');
                        prev.push_str(text);
                        true
                    } else {
                        false
                    }
                } else {
                    false
                }
            }
            _ => false,
        };
        if !joined {
            out.push(line);
        }
    }
    out
}

/// In order, voices given their final identity, each stretch once, turns of speech joined.
pub fn tidy(lines: Vec<String>, me: &str, others: &str, map: &[Option<usize>]) -> (Vec<String>, usize) {
    let (lines, n) = without_doubles(apply_speakers(in_order(lines), others, me, map), me);
    (join_turns(lines), n)
}

/// What marks a line as said outside the meeting: kept in the transcript, left out of the notes.
pub const OUTSIDE: &str = "(hors réunion)";
/// After a goodbye, a silence of this many seconds ends the meeting: what follows is something else.
pub const END_GAP: f32 = 120.0;
/// A few lines followed by a silence of this many seconds, at the start, are not the meeting yet.
pub const START_GAP: f32 = 240.0;

const CLOSINGS: &[&str] = &[
    "au revoir",
    "bonne journee",
    "bonne fin de journee",
    "bonne soiree",
    "a bientot",
    "a la prochaine",
    "bon week-end",
    "bon weekend",
    "merci a tous",
    "merci tout le monde",
    "goodbye",
    "see you",
    "thanks everyone",
    "thank you all",
    "thank you everyone",
    "have a good day",
    "have a nice day",
    "talk soon",
    "bye",
    "ciao",
    "auf wiedersehen",
    "bis bald",
];

fn is_closing(line: &str) -> bool {
    let text: String = split_time(line)
        .1
        .to_lowercase()
        .chars()
        .map(|c| match c {
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'à' | 'â' => 'a',
            'î' | 'ï' => 'i',
            'ô' => 'o',
            'ù' | 'û' => 'u',
            c if c.is_alphanumeric() || c == '-' => c,
            _ => ' ',
        })
        .collect();
    let padded = format!(" {} ", text.split_whitespace().collect::<Vec<_>>().join(" "));
    CLOSINGS.iter().any(|c| padded.contains(&format!(" {c} ")))
}

/// Puts the mark `OUTSIDE` in a line, after its time and its speaker.
fn mark(line: &str) -> String {
    let (tag, rest) = split_time(line);
    let rest = rest.trim_start();
    let body = match rest.split_once(" : ") {
        Some((who, text)) if who.split_whitespace().count() <= 4 => format!("{who} : {OUTSIDE} {text}"),
        _ => format!("{OUTSIDE} {rest}"),
    };
    match tag {
        Some(t) => format!("{t} {body}"),
        None => body,
    }
}

/// Marks what is not the meeting: the lines after a goodbye and a long silence (the recording went on
/// capturing something else), and a few lines at the start followed by a long silence (the meeting had not
/// begun). `lines` must be in order. Returns the lines and how many were marked.
pub fn mark_outside(lines: Vec<String>) -> (Vec<String>, usize) {
    let times: Vec<Option<f32>> = lines.iter().map(|l| line_secs(l)).collect();
    let timed: Vec<usize> = (0..lines.len()).filter(|i| times[*i].is_some()).collect();
    let (Some(&first), Some(&last)) = (timed.first(), timed.last()) else { return (lines, 0) };
    let (t0, t1) = (times[first].unwrap_or(0.0), times[last].unwrap_or(0.0));
    let span = (t1 - t0).max(1.0);
    let mut outside = vec![false; lines.len()];
    // the end: the first goodbye in the second half of the recording that is followed by a long silence
    for w in timed.windows(2) {
        let (a, b) = (w[0], w[1]);
        let (ta, tb) = (times[a].unwrap_or(0.0), times[b].unwrap_or(0.0));
        if tb - ta >= END_GAP && ta - t0 >= span * 0.5 && is_closing(&lines[a]) {
            for o in outside.iter_mut().skip(b) {
                *o = true;
            }
            break;
        }
    }
    // the start: at most three lines, then a long silence, in the first third
    for (k, w) in timed.windows(2).enumerate() {
        let (a, b) = (w[0], w[1]);
        let (ta, tb) = (times[a].unwrap_or(0.0), times[b].unwrap_or(0.0));
        if k >= 3 || ta - t0 > span / 3.0 {
            break;
        }
        if tb - ta >= START_GAP {
            for o in outside.iter_mut().take(b) {
                *o = true;
            }
            break;
        }
    }
    let n = outside.iter().filter(|o| **o).count();
    let out = lines.into_iter().zip(outside).map(|(l, o)| if o { mark(&l) } else { l }).collect();
    (out, n)
}

/// The text without the lines marked `OUTSIDE`: what the notes are written from.
pub fn meeting_only(transcript: &str) -> String {
    transcript.lines().filter(|l| !l.contains(OUTSIDE)).collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn times_are_read_in_minutes_and_in_hours() {
        assert_eq!(line_secs("[12:31] Me : hi"), Some(751.0));
        assert_eq!(line_secs("[1:02:03] Me : hi"), Some(3723.0));
        assert_eq!(line_secs("no tag"), None);
    }

    #[test]
    fn lines_come_out_in_the_order_of_the_recording() {
        let out = in_order(v(&[
            "[46:02] Speaker 1 : last",
            "[11:51] Me : early",
            "continued without a tag",
            "[00:28] Speaker 2 : b",
            "[00:24] Me : a",
        ]));
        let times: Vec<f32> = out.iter().filter_map(|l| line_secs(l)).collect();
        assert!(times.windows(2).all(|w| w[0] <= w[1]), "{out:?}");
        // the line without a tag stays after the one it followed
        let i = out.iter().position(|l| l.starts_with("[11:51]")).unwrap();
        assert_eq!(out[i + 1], "continued without a tag");
    }

    #[test]
    fn the_same_voice_heard_on_both_tracks_is_kept_once_and_mine_wins() {
        // case C: my voice on my microphone, and again 300 ms later through a colleague's microphone
        let lines = v(&[
            "[10:00] Me : alors on avance sur le plan de test pour jeudi",
            "[10:01] Speaker 4 : alors on avance sur le plan de test pour jeudi",
            "[10:09] Speaker 2 : d'accord merci",
        ]);
        let (out, n) = tidy(lines, "Me", "Speaker", &[]);
        assert_eq!(n, 1);
        assert_eq!(out.len(), 2);
        assert!(out[0].contains("Me :"));
    }

    #[test]
    fn voices_get_their_final_identity_and_my_copy_on_the_other_track_goes() {
        // case C: voices 1 and 2 are one person, voice 4 is me heard through a colleague's microphone
        let lines = v(&[
            "[10:00] Me : on avance sur le plan de test pour jeudi",
            "[10:01] Speaker 4 : on avance sur le plan de test pour jeudi",
            "[10:05] Speaker 1 : oui d'accord pour jeudi",
            "[10:09] Speaker 2 : et le budget sera validé vendredi",
        ]);
        let map = [Some(0), Some(0), Some(1), None];
        let (out, doubles) = tidy(lines, "Me", "Speaker", &map);
        assert_eq!(doubles, 1);
        assert_eq!(out.len(), 2, "{out:?}");
        assert!(out[0].starts_with("[10:00] Me :"));
        assert!(out[1].starts_with("[10:05] Speaker 1 :") && out[1].contains("budget"), "{out:?}");
    }

    #[test]
    fn a_far_away_line_of_the_same_voice_is_a_new_turn() {
        let out = join_turns(v(&["[00:10] Speaker 1 : a", "[00:20] Speaker 1 : b", "[02:00] Speaker 1 : c"]));
        assert_eq!(out, v(&["[00:10] Speaker 1 : a b", "[02:00] Speaker 1 : c"]));
    }

    #[test]
    fn two_people_saying_something_different_are_not_doubles() {
        let lines = v(&["[10:00] Me : on avance sur le plan de test", "[10:01] Speaker 2 : le budget est validé hier"]);
        assert_eq!(tidy(lines, "Me", "Speaker", &[]).1, 0);
    }

    #[test]
    fn far_apart_lines_are_not_doubles_and_the_longer_text_wins_between_others() {
        let far = v(&[
            "[10:00] Speaker 1 : on avance sur le plan de test",
            "[10:30] Speaker 2 : on avance sur le plan de test",
        ]);
        assert_eq!(tidy(far, "Me", "Speaker", &[]).1, 0);
        let near = v(&[
            "[10:00] Speaker 1 : on avance sur le plan de test pour jeudi prochain",
            "[10:01] Speaker 2 : on avance sur le plan de test",
        ]);
        let (out, n) = tidy(near, "Me", "Speaker", &[]);
        assert_eq!(n, 1);
        assert!(out[0].contains("jeudi prochain"));
    }
    #[test]
    fn what_comes_after_the_goodbyes_and_a_long_silence_is_not_the_meeting() {
        let lines: Vec<String> = [
            "[00:10] Me : bonjour",
            "[03:00] Speaker 1 : on commence",
            "[06:00] Me : premier point",
            "[09:00] Speaker 1 : deuxième point",
            "[20:00] Speaker 1 : on passe au budget",
            "[47:50] Speaker 2 : merci à tous, bonne journée",
            "[47:58] Me : au revoir",
            "[57:32] Speaker 3 : tu as vu le match hier",
            "[1:00:37] Speaker 3 : oui",
        ]
        .map(String::from)
        .to_vec();
        let (out, n) = mark_outside(lines.clone());
        assert_eq!(n, 2);
        assert!(out[7].contains("Speaker 3 : (hors réunion) tu as vu"), "{}", out[7]);
        assert!(!out[6].contains(OUTSIDE));
        let text = meeting_only(&out.join("\n"));
        assert!(text.contains("au revoir") && !text.contains("match"));
        // a goodbye in the middle, with people talking on within two minutes, ends nothing
        let mut mid = lines.clone();
        mid[7] = "[48:30] Speaker 3 : une dernière chose sur le budget".into();
        mid[8] = "[50:10] Speaker 3 : voilà".into();
        assert_eq!(mark_outside(mid).1, 0);
    }

    #[test]
    fn a_few_lines_then_a_long_silence_at_the_start_are_not_the_meeting_yet() {
        let lines: Vec<String> = [
            "[00:05] Me : tu m'entends",
            "[00:09] Speaker 1 : oui",
            "[06:30] Speaker 1 : bon on commence",
            "[20:00] Me : le budget",
            "[40:00] Speaker 1 : ok",
            "[60:00] Me : fin",
        ]
        .map(String::from)
        .to_vec();
        let (out, n) = mark_outside(lines);
        assert_eq!(n, 2);
        assert!(out[0].contains(OUTSIDE) && out[1].contains(OUTSIDE) && !out[2].contains(OUTSIDE));
    }
}

#[cfg(test)]
mod order_tests {
    use super::*;

    #[test]
    fn a_late_line_goes_back_to_its_time_while_recording() {
        let page = ["[00:08] Me : a", "[00:20] Speaker 1 : b"];
        assert_eq!(place_of(&page, "[00:06] Speaker 1 : c"), 0);
        assert_eq!(place_of(&page, "[00:08] Speaker 1 : c"), 1);
        assert_eq!(place_of(&page, "[00:30] Speaker 1 : c"), 2);
        assert_eq!(place_of(&page, "no time"), 2);
        assert_eq!(place_of(&[], "[00:01] Me : a"), 0);
    }

    #[test]
    fn a_passage_heard_twice_five_seconds_apart_is_kept_once() {
        let v = |x: &[&str]| x.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let (out, n) = without_doubles(
            v(&[
                "[11:37] Speaker 2 : nous allons présenter la feuille de route au comité vendredi",
                "[11:42] Speaker 3 : nous allons présenter la feuille de route comité",
            ]),
            "Me",
        );
        assert_eq!((out.len(), n), (1, 1), "{out:?}");
        let (out, n) = without_doubles(
            v(&["[00:06] Speaker 1 : Yes, parfaitement", "[00:07] Speaker 2 : Yes parfaitement."]),
            "Me",
        );
        assert_eq!((out.len(), n), (1, 1), "{out:?}");
        // the same person agreeing twice, or two short answers apart, are real
        for keep in [
            v(&["[00:06] Speaker 1 : oui parfaitement", "[00:07] Speaker 1 : oui parfaitement"]),
            v(&["[00:06] Speaker 1 : oui parfaitement", "[00:11] Speaker 2 : oui parfaitement"]),
        ] {
            assert_eq!(without_doubles(keep, "Me").1, 0);
        }
    }
}

/// The voice that says nearly everything: its label and its share (0 to 1) of what was said, when it is over
/// 80 % of a transcript of some length. Several people told as one voice is the usual cause (one room
/// microphone, voices too alike), and the notes then give all of it to one person.
pub fn dominant_voice(lines: &[String]) -> Option<(String, f32)> {
    let mut by: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    let mut total = 0usize;
    for l in lines {
        let (_, text) = split_time(l.trim());
        let Some((label, said)) = text.split_once(" : ") else { continue };
        let n = said.chars().count();
        *by.entry(label.trim().to_string()).or_default() += n;
        total += n;
    }
    if total < 3000 {
        return None;
    }
    let (label, n) = by.into_iter().max_by_key(|(_, n)| *n)?;
    let share = n as f32 / total as f32;
    (share > 0.8).then_some((label, share))
}

#[cfg(test)]
mod dominant_tests {
    use super::*;

    #[test]
    fn one_voice_over_eighty_percent_is_reported() {
        let long = "mot ".repeat(300);
        let mut lines = vec![format!("[00:10] Speaker 1 : {long}"); 4];
        lines.push("[10:00] Speaker 2 : bonjour".to_string());
        let (who, share) = dominant_voice(&lines).unwrap();
        assert_eq!(who, "Speaker 1");
        assert!(share > 0.95);
        // a short transcript, or a shared one, says nothing
        assert!(dominant_voice(&lines[4..]).is_none());
        let shared = vec![format!("Speaker 1 : {long}"), format!("Speaker 2 : {long}"), format!("Speaker 3 : {long}")];
        assert!(dominant_voice(&shared).is_none());
    }
}
