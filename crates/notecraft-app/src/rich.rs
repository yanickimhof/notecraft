//! Text formatting shared by the places that edit a short rich text: page blocks, table cells and database
//! cells. Applying a format or a link to a string, the format bar and the link address field live here.

use crate::i18n::{tr, Lang};
use crate::theme::Palette;
use eframe::egui::{self, text::CCursor, text::CCursorRange, Id, Key, Modifiers, Rect, RichText, Sense, Ui, Vec2};
use notecraft_core::{blocks, inline};

/// What the format bar applies.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Format {
    Style(inline::StyleKind),
    Color(Option<&'static str>),
    Highlight(Option<&'static str>),
    Fill(Option<&'static str>),
}

/// The text without any wrapping markers: where "the whole text" starts and ends (chars).
fn whole(body: &str) -> (usize, usize) {
    let mask = inline::marker_mask(body);
    match (mask.iter().position(|m| !m), mask.iter().rposition(|m| !m)) {
        (Some(first), Some(last)) => (first, last + 1),
        _ => (0, body.chars().count()),
    }
}

/// The selection if there is one, otherwise the whole text.
fn target(body: &str, range: Option<(usize, usize)>) -> (usize, usize) {
    let n = body.chars().count();
    match range {
        Some((a, b)) if a != b => (a.min(b).min(n), a.max(b).min(n)),
        // the whole text without the markers that already wrap it, so a second press undoes the first
        _ => whole(body),
    }
}

/// Apply `f` to the chars `range` of a cell (or to all of it). Returns the new text and the new selection.
/// A cell's fill colour is kept in front of the text and is not part of the range.
pub fn apply(text: &str, range: Option<(usize, usize)>, f: Format) -> (String, Option<(usize, usize)>) {
    let (fill, body) = inline::split_fill(text);
    if let Format::Fill(name) = f {
        return (inline::set_fill(text, name), None);
    }
    if body.is_empty() {
        return (text.to_string(), None);
    }
    let sel = target(body, range);
    let (t, sel) = match f {
        Format::Style(kind) => inline::toggle_style(body, sel, kind),
        Format::Color(name) => inline::set_color(body, sel, name),
        Format::Highlight(name) => inline::set_highlight(body, sel, name),
        Format::Fill(_) => unreachable!("handled above"),
    };
    (inline::set_fill(&t, fill), Some(sel))
}

// ------------------------------------------------------------------ links

/// Byte offsets (label start, address start, address end) of the `[label](address)` link under a caret.
pub fn link_target_at(text: &str, char_pos: usize) -> Option<(usize, usize, usize)> {
    let at = inline::char_offset_to_byte(text, char_pos);
    let seg = inline::parse(text)
        .into_iter()
        .find(|s| !s.marker && s.style.link.is_some() && (s.range.contains(&at) || s.range.end == at))?;
    let rest = text.get(seg.range.end..)?.strip_prefix("](")?;
    let close = rest.find(')')?;
    Some((seg.range.start, seg.range.end + 2, seg.range.end + 2 + close))
}

/// Make a typed address usable: `example.com` gets `https://`, `me@example.com` gets `mailto:`.
pub fn normalize_url(s: &str) -> String {
    let s = s.trim();
    let has_scheme = s.contains("://") || s.starts_with("mailto:") || s.starts_with("tel:");
    if s.is_empty() || has_scheme || s.starts_with(['/', '.', '#']) || s.contains(' ') {
        s.to_string()
    } else if s.contains('@') && !s.contains('/') {
        format!("mailto:{s}")
    } else if s.split('/').next().is_some_and(|host| host.contains('.')) {
        format!("https://{s}")
    } else {
        s.to_string()
    }
}

/// An address as stored between the parentheses of a link.
fn stored(url: &str) -> String {
    normalize_url(url).replace(' ', "%20")
}

/// A link being added to, or changed in, a cell.
#[derive(Clone, Debug, PartialEq)]
pub struct LinkEdit {
    /// Chars of the label when the link is new.
    pub range: (usize, usize),
    /// Byte offsets of the link being changed.
    pub existing: Option<(usize, usize, usize)>,
    pub url: String,
}

impl LinkEdit {
    /// Start from a cell: a selection becomes the label; a caret inside a link edits it; otherwise the whole
    /// text becomes the label.
    pub fn new(text: &str, range: Option<(usize, usize)>) -> Self {
        let body = inline::split_fill(text).1;
        let selected = range.filter(|(a, b)| a != b);
        let existing = match (selected, range) {
            (None, Some((a, _))) => link_target_at(body, a),
            _ => None,
        };
        // a cell that is one link and nothing else is edited even when the caret rests at its edge
        let existing = existing.or_else(|| {
            let (a, b) = whole(body);
            (selected.is_none() && a < b).then(|| link_target_at(body, (a + b) / 2)).flatten().filter(|l| {
                body[..l.0].chars().all(|c| c == '[' || c == '*' || c == '_' || c == '~') && l.2 + 1 >= body.len()
            })
        });
        let url = existing.map(|(_, d0, d1)| body[d0..d1].replace("%20", " ")).unwrap_or_default();
        LinkEdit { range: target(body, selected), existing, url }
    }

    /// The cell with the link applied, or removed when `unlink` (or the address was cleared). `None` when
    /// there is nothing to change.
    pub fn apply_to(&self, text: &str, unlink: bool) -> Option<String> {
        let (fill, body) = inline::split_fill(text);
        let new = match self.existing {
            Some((label, d0, d1)) => {
                let valid = d1 < body.len() && label >= 1 && label + 2 <= d0 && body.is_char_boundary(d0);
                if !valid {
                    return None;
                }
                if unlink || self.url.trim().is_empty() {
                    format!("{}{}{}", &body[..label - 1], &body[label..d0 - 2], &body[d1 + 1..])
                } else {
                    format!("{}{}{}", &body[..d0], stored(&self.url), &body[d1..])
                }
            }
            None if unlink || self.url.trim().is_empty() => return None,
            // an empty cell shows the address itself
            None if body.is_empty() => format!("[{}]({})", self.url.trim(), stored(&self.url)),
            None => inline::toggle_wrap(body, self.range, "[", &format!("]({})", stored(&self.url))).0,
        };
        Some(inline::set_fill(&new, fill))
    }
}

/// What happened in the link address field this frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LinkOutcome {
    Typing,
    Apply,
    Unlink,
    Cancel,
}

/// The floating link address field. An existing address arrives selected, so typing or pasting replaces it.
pub fn link_field(
    ctx: &egui::Context,
    pos: egui::Pos2,
    url: &mut String,
    existing: bool,
    lang: Lang,
) -> (Rect, LinkOutcome) {
    let mut out = LinkOutcome::Typing;
    if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
        out = LinkOutcome::Cancel;
    }
    let area = egui::Area::new(Id::unique("nc-link-popup")).order(egui::Order::Foreground).fixed_pos(pos);
    let area = area.show(ctx, |ui| {
        egui::Frame::popup(ui.style()).show(ui, |ui| {
            ui.horizontal(|ui| {
                let r = ui.add(
                    egui::TextEdit::singleline(url)
                        .id(Id::unique("nc-link-url"))
                        .desired_width(300.0)
                        .hint_text(tr(lang, "link_hint")),
                );
                if !r.has_focus() && !r.lost_focus() {
                    r.request_focus();
                    let n = url.chars().count();
                    let mut st = egui::text_edit::TextEditState::load(ui.ctx(), r.id).unwrap_or_default();
                    st.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(0), CCursor::new(n))));
                    st.store(ui.ctx(), r.id);
                }
                if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                    out = LinkOutcome::Apply;
                }
                let ok = ui.button(tr(lang, "done"));
                crate::widgets::a11y(&ok, tr(lang, "done"));
                if ok.clicked() {
                    out = LinkOutcome::Apply;
                }
                if existing && ui.button(tr(lang, "remove_link")).clicked() {
                    out = LinkOutcome::Unlink;
                }
                if ui.button("×").on_hover_text(tr(lang, "cancel")).clicked() {
                    out = LinkOutcome::Cancel;
                }
            });
        });
    });
    (area.response.rect, out)
}

// ------------------------------------------------------------------ the bar

/// ⌘B, ⌘I, ⌘U, ⇧⌘S, ⌘E.
pub fn style_shortcut(ctx: &egui::Context) -> Option<inline::StyleKind> {
    let cmd = Modifiers::COMMAND;
    let kinds = [
        (cmd, Key::B, inline::StyleKind::Bold),
        (cmd, Key::I, inline::StyleKind::Italic),
        (cmd, Key::U, inline::StyleKind::Underline),
        (Modifiers::COMMAND | Modifiers::SHIFT, Key::S, inline::StyleKind::Strike),
        (cmd, Key::E, inline::StyleKind::Code),
    ];
    ctx.input_mut(|i| kinds.into_iter().find(|(m, k, _)| i.consume_key(*m, *k)).map(|(_, _, s)| s))
}

/// A click in the format bar.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BarAction {
    Format(Format),
    Link,
    OpenLink,
}

/// Which colour row of the bar is open.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum BarMenu {
    #[default]
    Closed,
    Text,
    Highlight,
    Fill,
}

/// What the bar offers besides the text styles and colour.
#[derive(Clone, Copy, Debug, Default)]
pub struct BarOptions {
    /// Cell background colour.
    pub fill: bool,
    /// A link button (only when a single cell is targeted).
    pub link: bool,
    /// An "open" button (the caret is inside a link).
    pub open: bool,
}

/// The floating format bar, just above `anchor`. Returns its rectangle and what was clicked.
pub fn format_bar(
    ctx: &egui::Context,
    id: Id,
    anchor: Rect,
    menu: &mut BarMenu,
    options: BarOptions,
    pal: &Palette,
    lang: Lang,
) -> (Rect, Option<BarAction>) {
    let mut action = None;
    let open_menu = *menu;
    let height = if open_menu == BarMenu::Closed { 40.0 } else { 72.0 };
    let area = egui::Area::new(id)
        .order(egui::Order::Foreground)
        .fixed_pos(egui::pos2(anchor.min.x.max(4.0), (anchor.min.y - height).max(4.0)))
        .show(ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                if open_menu != BarMenu::Closed {
                    swatches(ui, open_menu, &mut action, pal, lang);
                }
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    let items: [(RichText, inline::StyleKind, &str); 5] = [
                        (RichText::new("B").strong(), inline::StyleKind::Bold, "fmt_bold"),
                        (RichText::new("I").italics(), inline::StyleKind::Italic, "fmt_italic"),
                        (RichText::new("U").underline(), inline::StyleKind::Underline, "fmt_underline"),
                        (RichText::new("S").strikethrough(), inline::StyleKind::Strike, "fmt_strike"),
                        (RichText::new("</>").monospace(), inline::StyleKind::Code, "fmt_code"),
                    ];
                    for (label, kind, tip) in items {
                        if ui.button(label).on_hover_text(tr(lang, tip)).clicked() {
                            action = Some(BarAction::Format(Format::Style(kind)));
                        }
                    }
                    ui.separator();
                    let toggle = |m: BarMenu| if open_menu == m { BarMenu::Closed } else { m };
                    if ui
                        .button(RichText::new("A").color(pal.accent))
                        .on_hover_text(tr(lang, "color_text_title"))
                        .clicked()
                    {
                        *menu = toggle(BarMenu::Text);
                    }
                    if ui.button(highlight_label(pal)).on_hover_text(tr(lang, "fmt_highlight")).clicked() {
                        *menu = toggle(BarMenu::Highlight);
                    }
                    if options.fill && ui.button("▨").on_hover_text(tr(lang, "table_fill")).clicked() {
                        *menu = toggle(BarMenu::Fill);
                    }
                    if options.link {
                        ui.separator();
                        if ui.button(tr(lang, "link_button")).on_hover_text(tr(lang, "fmt_link")).clicked() {
                            action = Some(BarAction::Link);
                        }
                    }
                    if options.open && ui.button(tr(lang, "open")).clicked() {
                        action = Some(BarAction::OpenLink);
                    }
                });
            });
        });
    if matches!(action, Some(BarAction::Format(Format::Color(_) | Format::Highlight(_) | Format::Fill(_)))) {
        *menu = BarMenu::Closed;
    }
    (area.response.rect, action)
}

/// The "A" on a highlight fill that opens the highlight colours.
pub fn highlight_label(pal: &Palette) -> RichText {
    let text = RichText::new(" A ").color(pal.text);
    match crate::theme::highlight("green", pal.dark) {
        Some(fill) => text.background_color(fill),
        None => text,
    }
}

/// One row of highlight colours, "×" first. `Some(None)` removes the highlight.
pub fn highlight_swatches(ui: &mut Ui, pal: &Palette, lang: Lang) -> Option<Option<&'static str>> {
    let mut pick = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        if ui.button("×").on_hover_text(tr(lang, "highlight_none")).clicked() {
            pick = Some(None);
        }
        for (name, _, _) in inline::HIGHLIGHTS {
            let Some(fill) = crate::theme::highlight(name, pal.dark) else { continue };
            let (rect, r) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::click());
            let r = r.on_hover_text(tr(lang, &format!("color_{name}")));
            crate::widgets::a11y(&r, tr(lang, &format!("color_{name}")));
            ui.painter().circle_filled(rect.center(), if r.hovered() { 9.0 } else { 7.5 }, fill);
            ui.painter().circle_stroke(rect.center(), 7.5, egui::Stroke::new(1.0, pal.text_faint));
            if r.clicked() {
                pick = Some(Some(name));
            }
        }
    });
    pick
}

fn swatches(ui: &mut Ui, menu: BarMenu, action: &mut Option<BarAction>, pal: &Palette, lang: Lang) {
    if menu == BarMenu::Highlight {
        if let Some(name) = highlight_swatches(ui, pal, lang) {
            *action = Some(BarAction::Format(Format::Highlight(name)));
        }
        return;
    }
    let pick = |name| BarAction::Format(if menu == BarMenu::Text { Format::Color(name) } else { Format::Fill(name) });
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        if ui.button("×").on_hover_text(tr(lang, "color_text_default")).clicked() {
            *action = Some(pick(None));
        }
        for name in blocks::BLOCK_COLORS {
            let dot = pal.option_tokens(name).2;
            let (rect, r) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::click());
            let r = r.on_hover_text(tr(lang, &format!("color_{name}")));
            ui.painter().circle_filled(rect.center(), if r.hovered() { 9.0 } else { 7.5 }, dot);
            if r.clicked() {
                *action = Some(pick(Some(name)));
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_wraps_the_selection_or_the_whole_cell_and_keeps_the_fill() {
        let mut l = LinkEdit::new("see here", Some((4, 8)));
        l.url = "example.com".into();
        assert_eq!(l.apply_to("see here", false).unwrap(), "see [here](https://example.com)");
        let cell = inline::set_fill("Docs", Some("blue"));
        let mut l = LinkEdit::new(&cell, None);
        l.url = "example.com".into();
        let out = l.apply_to(&cell, false).unwrap();
        assert_eq!(inline::split_fill(&out), (Some("blue"), "[Docs](https://example.com)"));
        let mut l = LinkEdit::new("", None);
        l.url = "example.com".into();
        assert_eq!(l.apply_to("", false).unwrap(), "[example.com](https://example.com)");
    }

    #[test]
    fn an_existing_link_is_changed_or_removed() {
        let cell = "[Docs](https://a.example)";
        let mut l = LinkEdit::new(cell, Some((3, 3)));
        assert_eq!(l.url, "https://a.example");
        l.url = "b.example".into();
        assert_eq!(l.apply_to(cell, false).unwrap(), "[Docs](https://b.example)");
        assert_eq!(l.apply_to(cell, true).unwrap(), "Docs");
        // without a caret, a cell that is only a link is still edited rather than wrapped twice
        assert_eq!(LinkEdit::new(cell, None).url, "https://a.example");
    }

    #[test]
    fn a_format_without_selection_applies_to_everything_and_undoes() {
        let bold = Format::Style(inline::StyleKind::Bold);
        let (once, _) = apply("word", None, bold);
        assert_eq!(once, "**word**");
        assert_eq!(apply(&once, None, bold).0, "word");
        assert_eq!(apply("", None, bold).0, "");
    }
}
