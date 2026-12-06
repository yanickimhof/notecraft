//! Search by meaning: notes cut into passages, one vector per passage (made by an embedding model),
//! and a similarity search over them. The vectors live in the search index file, so they stay on this Mac
//! and can be dropped with it at any time.

/// Longest passage, in characters.
const PASSAGE_CHARS: usize = 900;
/// Most passages kept for one document (the start of a very long page is what is searched).
const MAX_PASSAGES: usize = 24;
/// Shortest text worth a vector.
const MIN_CHARS: usize = 12;

/// Passages of a document, each starting with the title so a passage alone still says what it is about.
/// Empty when the document has nothing to say.
pub fn passages(title: &str, body: &str) -> Vec<String> {
    let body = body.trim();
    if body.chars().count() < MIN_CHARS && title.trim().chars().count() < MIN_CHARS {
        return vec![];
    }
    let title = title.trim();
    let head = if title.is_empty() { String::new() } else { format!("{title}\n") };
    let room = PASSAGE_CHARS.saturating_sub(head.chars().count()).max(200);
    let mut out: Vec<String> = Vec::new();
    let mut cur = String::new();
    let push = |cur: &mut String, out: &mut Vec<String>| {
        if !cur.trim().is_empty() {
            out.push(format!("{head}{}", cur.trim()));
        }
        cur.clear();
    };
    for line in body.lines().map(str::trim).filter(|l| !l.is_empty()) {
        // a line longer than a passage is cut on a word boundary
        let mut rest = line;
        while rest.chars().count() > room {
            let cut = rest.char_indices().map(|(i, _)| i).nth(room).unwrap_or(rest.len());
            let cut = rest[..cut].rfind(' ').filter(|c| *c > room / 2).unwrap_or(cut);
            if !cur.is_empty() {
                push(&mut cur, &mut out);
            }
            cur.push_str(&rest[..cut]);
            push(&mut cur, &mut out);
            rest = rest[cut..].trim_start();
        }
        if cur.chars().count() + rest.chars().count() + 1 > room {
            push(&mut cur, &mut out);
        }
        if !cur.is_empty() {
            cur.push('\n');
        }
        cur.push_str(rest);
        if out.len() >= MAX_PASSAGES {
            break;
        }
    }
    push(&mut cur, &mut out);
    if out.is_empty() {
        out.push(title.to_string());
    }
    out.truncate(MAX_PASSAGES);
    out
}

/// A short fingerprint of what was embedded: when it changes, the document is embedded again.
pub fn fingerprint(title: &str, body: &str) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in title.bytes().chain([0u8]).chain(body.bytes()) {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}")
}

/// The vector scaled to length 1, so that the dot product of two vectors is their cosine.
pub fn normalize(mut v: Vec<f32>) -> Vec<f32> {
    let n = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if n > 0.0 {
        v.iter_mut().for_each(|x| *x /= n);
    }
    v
}

pub fn encode(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}

pub fn decode(b: &[u8]) -> Vec<f32> {
    b.as_chunks::<4>().0.iter().map(|c| f32::from_le_bytes(*c)).collect()
}

pub fn dot(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

/// A document waiting for its vectors.
#[derive(Debug, Clone, PartialEq)]
pub struct Pending {
    pub key: String,
    pub fingerprint: String,
    pub passages: Vec<String>,
}

/// A document found by meaning.
#[derive(Debug, Clone, PartialEq)]
pub struct Match {
    pub key: String,
    pub score: f32,
    /// The passage that matched best.
    pub passage: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_text_gives_no_passage_and_long_text_is_cut_with_the_title_on_each() {
        assert!(passages("", "hi").is_empty());
        let body =
            (0..60).map(|i| format!("Line number {i} about the garden and the roses.")).collect::<Vec<_>>().join("\n");
        let p = passages("Garden", &body);
        assert!(p.len() > 2);
        assert!(p.iter().all(|x| x.starts_with("Garden\n") && x.chars().count() <= PASSAGE_CHARS + 10));
    }

    #[test]
    fn a_very_long_line_is_cut_and_a_huge_page_is_capped() {
        let one = "word ".repeat(2000);
        let p = passages("T", &one);
        assert!(p.len() > 5 && p.iter().all(|x| x.chars().count() <= PASSAGE_CHARS + 10));
        let huge =
            (0..5000).map(|i| format!("paragraph {i} with enough words to count")).collect::<Vec<_>>().join("\n");
        assert_eq!(passages("T", &huge).len(), MAX_PASSAGES);
    }

    #[test]
    fn vectors_round_trip_and_normalise() {
        let v = normalize(vec![3.0, 4.0]);
        assert!((dot(&v, &v) - 1.0).abs() < 1e-6);
        assert_eq!(decode(&encode(&v)), v);
        assert_ne!(fingerprint("a", "b"), fingerprint("a", "c"));
    }
}
