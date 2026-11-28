//! Character index and cursor helpers shared by the editor.

use super::*;

pub(super) fn char_len(s: &str) -> usize {
    s.chars().count()
}

pub(super) fn split_at_char(s: &str, ci: usize) -> (String, String) {
    let b = inline::char_offset_to_byte(s, ci);
    (s[..b].to_string(), s[b..].to_string())
}

pub(super) fn remove_chars(s: &str, from: usize, to: usize) -> String {
    let a = inline::char_offset_to_byte(s, from);
    let b = inline::char_offset_to_byte(s, to);
    format!("{}{}", &s[..a], &s[b..])
}

pub(super) fn text_id(block: u64) -> Id {
    Id::unique(("nc-block", block))
}

pub(super) fn cursor_range(ctx: &egui::Context, id: Id) -> Option<(usize, usize)> {
    let st = egui::text_edit::TextEditState::load(ctx, id)?;
    let r = st.cursor.char_range()?;
    let a = r.primary.index.0;
    let b = r.secondary.index.0;
    Some((a.min(b), a.max(b)))
}

/// Where the moving end of the selection (the caret itself when nothing is selected) sits.
pub(super) fn cursor_head(ctx: &egui::Context, id: Id) -> Option<usize> {
    let st = egui::text_edit::TextEditState::load(ctx, id)?;
    Some(st.cursor.char_range()?.primary.index.0)
}

/// Where the fixed end of the selection sits.
pub(super) fn cursor_anchor(ctx: &egui::Context, id: Id) -> Option<usize> {
    let st = egui::text_edit::TextEditState::load(ctx, id)?;
    Some(st.cursor.char_range()?.secondary.index.0)
}

pub(super) fn set_cursor(ctx: &egui::Context, id: Id, caret: Caret, len: usize) {
    let mut st = egui::text_edit::TextEditState::load(ctx, id).unwrap_or_default();
    let range = match caret {
        Caret::Start => CCursorRange::one(CCursor::new(0)),
        Caret::End => CCursorRange::one(CCursor::new(len)),
        Caret::At(i) => CCursorRange::one(CCursor::new(i.min(len))),
        Caret::Select(a, b) => CCursorRange::two(CCursor::new(a.min(len)), CCursor::new(b.min(len))),
    };
    st.cursor.set_char_range(Some(range));
    st.store(ctx, id);
}

/// The paragraph is exactly one `[[mention]]` → shown as a page link block.
pub(super) fn sole_mention(text: &str) -> Option<&str> {
    let t = text.trim();
    let inner = t.strip_prefix("[[")?.strip_suffix("]]")?;
    (!inner.contains("]]") && !inner.contains("[[") && !inner.is_empty()).then_some(inner)
}

/// Number of characters a cell shows: inline markup (`**`, `<span ...>`, link targets) takes no room.
pub(super) fn visible_len(t: &str) -> usize {
    let mut n = 0;
    let mut in_tag = false;
    let mut in_url = false;
    let mut prev = ' ';
    for ch in t.chars() {
        match ch {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            _ if in_tag => {}
            '(' if prev == ']' => in_url = true,
            ')' if in_url => in_url = false,
            _ if in_url => {}
            '*' | '`' | '~' => {}
            _ => n += 1,
        }
        prev = ch;
    }
    n
}
