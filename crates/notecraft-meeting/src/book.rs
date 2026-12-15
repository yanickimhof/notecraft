//! The voice book: the voices of people the person has named in earlier meetings, kept on this Mac only.
//!
//! What is kept is a short vector of numbers per person (the average of what the speaker model heard), never
//! the audio. It is off by default (`remember_voices` in the settings), each voice can be forgotten alone and
//! the whole book can be erased. A match is only ever a suggestion: the card asks "Paul ?" and one click
//! confirms.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Cosine similarity from which a voice is offered the name of a person of the book. Higher than
/// `SAME_SPEAKER_COSINE`: a wrong name in a transcript is worse than a missing one.
pub const BOOK_COSINE: f32 = 0.60;

/// Seconds of speech at which a voice of the book stops moving much (older meetings weigh at most this).
const MAX_WEIGHT: f32 = 900.0;

/// A voice with less speech than this is not worth keeping.
pub const MIN_SECS: f32 = 10.0;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Entry {
    pub name: String,
    pub centre: Vec<f32>,
    pub secs: f32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Book {
    pub entries: Vec<Entry>,
}

pub fn path() -> PathBuf {
    crate::models::app_data().join("voice-book.json")
}

fn cosine(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() || a.is_empty() {
        return 0.0;
    }
    let dot: f32 = a.iter().zip(b).map(|(x, y)| x * y).sum();
    let na = a.iter().map(|x| x * x).sum::<f32>().sqrt();
    let nb = b.iter().map(|x| x * x).sum::<f32>().sqrt();
    if na < 1e-9 || nb < 1e-9 {
        0.0
    } else {
        dot / (na * nb)
    }
}

impl Book {
    pub fn load() -> Book {
        std::fs::read_to_string(path()).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
    }

    pub fn save(&self) -> std::io::Result<()> {
        let p = path();
        if let Some(dir) = p.parent() {
            std::fs::create_dir_all(dir)?;
        }
        // written next to the book and renamed, so a crash never leaves half a file; readable by the user only
        let tmp = p.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_string(self).unwrap_or_default())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))?;
        }
        std::fs::rename(tmp, p)
    }

    /// Erases the book from this Mac.
    pub fn erase() -> std::io::Result<()> {
        match std::fs::remove_file(path()) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }

    /// The person whose voice this is, when one is close enough, with how close. Only the `among` names are
    /// compared when the list is not empty (the attendees expected): fewer candidates, fewer mistakes.
    pub fn recognise(&self, voice: &[f32], among: &[String]) -> Option<(&str, f32)> {
        self.entries
            .iter()
            .filter(|e| among.is_empty() || among.iter().any(|n| n.eq_ignore_ascii_case(&e.name)))
            .map(|e| (e.name.as_str(), cosine(&e.centre, voice)))
            .filter(|(_, c)| *c >= BOOK_COSINE)
            .max_by(|a, b| a.1.total_cmp(&b.1))
    }

    /// Remembers what a named voice sounded like in this meeting: a new entry, or the weighted average with the
    /// one already there.
    pub fn learn(&mut self, name: &str, voice: &[f32], secs: f32) {
        let name = name.trim();
        if name.is_empty() || voice.is_empty() || secs < MIN_SECS {
            return;
        }
        match self.entries.iter_mut().find(|e| e.name.eq_ignore_ascii_case(name)) {
            Some(e) if e.centre.len() == voice.len() => {
                let wa = e.secs.min(MAX_WEIGHT);
                let mut merged: Vec<f32> = e.centre.iter().zip(voice).map(|(a, b)| a * wa + b * secs).collect();
                let n = merged.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-9);
                merged.iter_mut().for_each(|x| *x /= n);
                e.centre = merged;
                e.secs = wa + secs;
            }
            Some(e) => {
                // another speaker model than the one that made the entry: start again
                e.centre = voice.to_vec();
                e.secs = secs;
            }
            None => self.entries.push(Entry { name: name.to_string(), centre: voice.to_vec(), secs }),
        }
    }

    /// Forgets one person.
    pub fn forget(&mut self, name: &str) -> bool {
        let before = self.entries.len();
        self.entries.retain(|e| !e.name.eq_ignore_ascii_case(name.trim()));
        self.entries.len() != before
    }

    pub fn names(&self) -> Vec<String> {
        self.entries.iter().map(|e| e.name.clone()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unit(v: [f32; 4]) -> Vec<f32> {
        let n = v.iter().map(|x| x * x).sum::<f32>().sqrt();
        v.iter().map(|x| x / n).collect()
    }

    #[test]
    fn a_named_voice_is_found_again_and_a_stranger_is_not() {
        let mut b = Book::default();
        b.learn("Paul", &unit([1.0, 0.1, 0.0, 0.0]), 60.0);
        b.learn("Nina", &unit([0.0, 0.0, 1.0, 0.2]), 60.0);
        let heard = unit([0.9, 0.2, 0.0, 0.1]);
        assert_eq!(b.recognise(&heard, &[]).map(|r| r.0), Some("Paul"));
        assert!(b.recognise(&unit([0.0, 1.0, 0.0, 0.0]), &[]).is_none());
    }

    #[test]
    fn only_the_people_expected_are_compared() {
        let mut b = Book::default();
        b.learn("Paul", &unit([1.0, 0.0, 0.0, 0.0]), 60.0);
        let heard = unit([1.0, 0.05, 0.0, 0.0]);
        assert!(b.recognise(&heard, &["Nina".to_string()]).is_none());
        assert_eq!(b.recognise(&heard, &["paul".to_string()]).map(|r| r.0), Some("Paul"));
    }

    #[test]
    fn a_few_seconds_of_speech_are_not_kept_and_a_second_meeting_averages() {
        let mut b = Book::default();
        b.learn("Paul", &unit([1.0, 0.0, 0.0, 0.0]), 3.0);
        assert!(b.entries.is_empty());
        b.learn("Paul", &unit([1.0, 0.0, 0.0, 0.0]), 30.0);
        b.learn("paul", &unit([0.9, 0.3, 0.0, 0.0]), 30.0);
        assert_eq!(b.entries.len(), 1);
        assert!((b.entries[0].secs - 60.0).abs() < 0.01);
    }

    #[test]
    fn one_voice_is_forgotten_alone() {
        let mut b = Book::default();
        b.learn("Paul", &unit([1.0, 0.0, 0.0, 0.0]), 30.0);
        b.learn("Nina", &unit([0.0, 1.0, 0.0, 0.0]), 30.0);
        assert!(b.forget("PAUL"));
        assert_eq!(b.names(), vec!["Nina".to_string()]);
        assert!(!b.forget("Paul"));
    }
}
