//! Finding a meeting block on a page, and reading and renaming the speakers in its transcript.

use super::*;

/// Where the transcript and the notes of the meeting block at `i` are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Located {
    /// Index of the "Transcript" toggle that belongs to this meeting.
    pub transcript: Option<usize>,
    /// Blocks between the meeting block and its transcript: the notes (empty when there are none).
    pub notes: Range<usize>,
}

pub(super) fn is_transcript_title(text: &str) -> bool {
    let t = text.trim().to_lowercase();
    let (en, fr) = both("meeting_transcript");
    t == en.to_lowercase() || t == fr.to_lowercase()
}

/// Finds the transcript toggle after the meeting block at `i` (before the next meeting block).
pub fn locate(blocks: &[Block], i: usize) -> Located {
    let depth = blocks[i].depth;
    for (j, b) in blocks.iter().enumerate().skip(i + 1) {
        if b.kind == BlockKind::Meeting {
            break;
        }
        if matches!(b.kind, BlockKind::Toggle { .. }) && b.depth == depth && is_transcript_title(&b.text) {
            return Located { transcript: Some(j), notes: i + 1..j };
        }
    }
    Located { transcript: None, notes: i + 1..i + 1 }
}

/// The toggle that holds a meeting's transcript.
pub(super) fn is_transcript_block(b: &Block) -> bool {
    matches!(b.kind, BlockKind::Toggle { .. }) && is_transcript_title(&b.text)
}

/// The transcript text under the toggle at `j`: one paragraph per piece.
pub(super) fn transcript_text(blocks: &[Block], j: usize) -> String {
    let end = blocks::subtree_end(blocks, j);
    blocks[j + 1..end].iter().map(|b| b.text.trim()).filter(|t| !t.is_empty()).collect::<Vec<_>>().join("\n\n")
}

/// A speaker name must stay short and plain, so that a line "Name : text" is never mistaken for
/// ordinary prose ("Attention : the budget...").
pub(super) fn valid_speaker(name: &str) -> bool {
    let n = name.trim();
    !n.is_empty()
        && n.chars().count() <= 30
        && n.split_whitespace().count() <= 4
        && !n.contains('\n')
        && !n.contains(" : ")
}

/// The name in front of a transcript paragraph: "Speaker 2 : hello" gives "Speaker 2".
pub(super) fn speaker_of(text: &str) -> Option<&str> {
    // a line may start with the time it was said: "[12:31] Speaker 2 : hello"
    let (_, text) = notecraft_meeting::split_time(text);
    let (label, rest) = text.split_once(" : ")?;
    let label = label.trim();
    (valid_speaker(label) && !rest.trim().is_empty()).then_some(label)
}

/// The names the app gives by itself: "Me" / "Moi" and "Speaker N" / "Interlocuteur N".
pub(super) fn is_default_speaker(label: &str) -> bool {
    let (me_en, me_fr) = both("speaker_me");
    if [me_en, me_fr].iter().any(|m| m.eq_ignore_ascii_case(label)) {
        return true;
    }
    let (o_en, o_fr) = both("speaker_others");
    [o_en, o_fr].iter().any(|o| {
        label
            .strip_prefix(*o)
            .and_then(|r| r.strip_prefix(' '))
            .is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
    })
}

/// The speakers of the transcript under the toggle at `j`, in order of first appearance. A name counts
/// when the app gave it, or when it opens at least two paragraphs (a name you typed yourself).
pub fn speakers(blocks: &[Block], j: usize) -> Vec<String> {
    let end = blocks::subtree_end(blocks, j);
    let labels: Vec<&str> = blocks[j + 1..end].iter().filter_map(|b| speaker_of(&b.text)).collect();
    let mut out: Vec<String> = Vec::new();
    for l in &labels {
        if out.iter().any(|o| o == l) {
            continue;
        }
        if is_default_speaker(l) || labels.iter().filter(|x| *x == l).count() >= 2 {
            out.push((*l).to_string());
        }
    }
    out
}

/// Gives a speaker another name in every paragraph of the transcript under `j`; returns how many
/// paragraphs changed. A name already in use merges the two speakers. Invalid names change nothing.
pub fn rename_speaker(blocks: &mut [Block], j: usize, old: &str, new: &str) -> usize {
    let new = new.trim();
    if new == old || !valid_speaker(new) {
        return 0;
    }
    let end = blocks::subtree_end(blocks, j);
    let mut n = 0;
    for b in &mut blocks[j + 1..end] {
        if speaker_of(&b.text) == Some(old) {
            let (time, body) = notecraft_meeting::split_time(&b.text);
            let rest = body.split_once(" : ").map(|(_, r)| r.to_string()).unwrap_or_default();
            b.text = match time {
                Some(t) => format!("{t} {new} : {rest}"),
                None => format!("{new} : {rest}"),
            };
            n += 1;
        }
    }
    n
}
