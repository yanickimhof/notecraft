//! How documents are laid out on disk (format 2): the folder tree under `pages/`
//! mirrors the page tree, files are named after page titles, and attachments are
//! linked relative to the file, so the notes read well in any Markdown editor.
//!
//! In memory, attachment paths stay relative to the workspace (`assets/x.png`).
//! This module converts between the two forms and builds safe file names.

/// Longest file name stem, in bytes (the file system limit is 255).
const MAX_STEM_BYTES: usize = 180;

/// A file or folder name made from a page title, safe on macOS, Windows and Linux.
pub fn file_stem(title: &str) -> String {
    let cleaned: String = title
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '-',
            c if c.is_control() || c.is_whitespace() => ' ',
            c => c,
        })
        .collect();
    let mut s = cleaned.split(' ').filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ");
    s = s.trim_start_matches(['.', ' ']).to_string();
    let mut end = s.len().min(MAX_STEM_BYTES);
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    s.truncate(end);
    loop {
        let t = s.trim_end_matches(['.', ' ']);
        // `x.md` as a folder name would collide with the file of the page `x`
        let t = if t.to_ascii_lowercase().ends_with(".md") { &t[..t.len() - 3] } else { t };
        if t.len() == s.len() {
            break;
        }
        s.truncate(t.len());
    }
    let first = s.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase();
    let reserved = matches!(first.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (first.len() == 4
            && (first.starts_with("COM") || first.starts_with("LPT"))
            && first.ends_with(|c: char| c.is_ascii_digit()));
    if s.is_empty() {
        "Untitled".into()
    } else if reserved {
        format!("{s}_")
    } else {
        s
    }
}

/// Is `name` the stem, or the stem with a number added to tell two pages apart?
pub fn is_numbered(name: &str, stem: &str) -> bool {
    match name.strip_prefix(stem) {
        Some("") => true,
        Some(rest) => rest.strip_prefix(' ').is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())),
        None => false,
    }
}

/// Attachment links as written in a file `depth` folders below the workspace root.
pub fn to_disk(text: &str, depth: usize) -> String {
    let up = "../".repeat(depth);
    map_links(text, |rest| rest.starts_with("assets/").then(|| format!("{up}{rest}")))
}

/// Attachment links as used in memory (relative to the workspace root), whatever their depth on disk.
pub fn from_disk(text: &str) -> String {
    map_links(text, |rest| {
        let mut r = rest;
        while let Some(x) = r.strip_prefix("../") {
            r = x;
        }
        (r.len() < rest.len() && r.starts_with("assets/")).then(|| r.to_string())
    })
}

/// Call `f` with what follows `](` (or `](<`) of every Markdown link outside code; `Some`
/// replaces that remainder of the line. The front matter is left alone.
fn map_links(text: &str, f: impl Fn(&str) -> Option<String>) -> String {
    if !text.contains("assets/") {
        return text.to_string();
    }
    let (_, body) = crate::frontmatter::split(text);
    let head = &text[..text.len() - body.len()];
    let mut out = String::with_capacity(text.len() + 64);
    out.push_str(head);
    let mut fence: Option<(char, usize)> = None;
    for line in body.split_inclusive('\n') {
        let t = line.trim_start_matches([' ', '\t', '>']);
        // a `~~~` fence carries at most a language name: `~~~~<u>title</u>`, left by two strikethroughs, is text
        let mark = t.chars().next().filter(|c| *c == '`' || *c == '~');
        let run = mark.map_or(0, |m| t.chars().take_while(|c| *c == m).count());
        match (fence, mark) {
            (Some((m, n)), Some(c)) if c == m && run >= n && t[run..].trim().is_empty() => {
                fence = None;
                out.push_str(line);
                continue;
            }
            (Some(_), _) => {
                out.push_str(line);
                continue;
            }
            (None, Some(c))
                if run >= 3
                    && !(c == '`' && t[run..].contains('`'))
                    && !(c == '~' && t[run..].trim().contains(|c: char| !c.is_alphanumeric() && c != '-')) =>
            {
                fence = Some((c, run));
                out.push_str(line);
                continue;
            }
            _ => {}
        }
        map_line(line, &f, &mut out);
    }
    out
}

fn map_line(line: &str, f: &impl Fn(&str) -> Option<String>, out: &mut String) {
    let b = line.as_bytes();
    let (mut i, mut copied) = (0, 0);
    while i < b.len() {
        if b[i] == b'`' {
            let n = b[i..].iter().take_while(|c| **c == b'`').count();
            // skip the code span when it is closed by a run of the same length
            let mut j = i + n;
            let mut end = None;
            while j < b.len() {
                if b[j] == b'`' {
                    let m = b[j..].iter().take_while(|c| **c == b'`').count();
                    if m == n {
                        end = Some(j + m);
                        break;
                    }
                    j += m;
                } else {
                    j += 1;
                }
            }
            i = end.unwrap_or(i + n);
            continue;
        }
        if b[i] == b']' && b.get(i + 1) == Some(&b'(') {
            let mut at = i + 2;
            if b.get(at) == Some(&b'<') {
                at += 1;
            }
            // `f` replaces the start of the target; it returns the whole rest of the line
            if let Some(new) = f(&line[at..]) {
                out.push_str(&line[copied..at]);
                let keep = new.find("assets/").map_or(new.len(), |p| p + "assets/".len());
                out.push_str(&new[..keep]);
                i = line.len() - (new.len() - keep);
                copied = i;
                continue;
            }
            i = at;
            continue;
        }
        i += 1;
    }
    out.push_str(&line[copied..]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_follow_the_depth_of_the_file() {
        let mem = "---\ncover: assets/c.jpg\n---\n![a](assets/a.png) [📎 b](<assets/b c.pdf>)\n";
        let disk = to_disk(mem, 3);
        assert!(disk.contains("![a](../../../assets/a.png) [📎 b](<../../../assets/b c.pdf>)"), "{disk}");
        assert!(disk.contains("cover: assets/c.jpg"));
        assert_eq!(from_disk(&disk), mem);
        assert_eq!(to_disk(&from_disk(&disk), 1), to_disk(mem, 1));
    }

    #[test]
    fn code_is_left_alone() {
        let mem = "`](assets/x)` and ![y](assets/y.png)\n```\n](assets/z)\n```\n> ~~~\n> [a](assets/q)\n> ~~~\n";
        let disk = to_disk(mem, 1);
        assert_eq!(disk, mem.replace("![y](assets/y.png)", "![y](../assets/y.png)"));
        assert_eq!(from_disk(&disk), mem);
    }

    #[test]
    fn other_links_are_untouched() {
        let t = "[a](https://x.com/assets/1) [b](../other/assets/2) [c](assetsx/3)";
        assert_eq!(to_disk(t, 2), t);
        assert_eq!(from_disk(t), t);
    }

    #[test]
    fn file_names_are_safe_everywhere() {
        assert_eq!(file_stem("Plan / draft: 2026?"), "Plan - draft- 2026-");
        assert_eq!(file_stem("  .hidden.  "), "hidden");
        assert_eq!(file_stem("Été à la mer"), "Été à la mer");
        assert_eq!(file_stem("notes.md"), "notes");
        assert_eq!(file_stem("CON"), "CON_");
        assert_eq!(file_stem(""), "Untitled");
        assert!(file_stem(&"é".repeat(400)).len() <= MAX_STEM_BYTES);
        assert!(is_numbered("Plan 2", "Plan") && is_numbered("Plan", "Plan") && !is_numbered("Plan B", "Plan"));
    }
}
