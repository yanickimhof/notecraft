//! A text property is rich text, like a table cell: bold, colours and links, with the same bar and shortcuts.

use super::*;
use crate::editor::{inline_job, paint_underlines, Base};
use crate::rich::{BarAction, BarMenu, BarOptions, Format, LinkEdit, LinkOutcome};
use eframe::egui::{text::CCursor, text::CCursorRange, text::LayoutJob, Key, Modifiers, Rect};

const SIZE: f32 = 14.0;

/// What a cell remembers between frames.
#[derive(Clone, Default)]
struct State {
    /// The cell was clicked and nothing was typed since: the bar shows even without a selection.
    clicked: bool,
    /// The selection (or caret) last seen, kept while the pointer is on the bar.
    range: Option<(usize, usize)>,
    menu: BarMenu,
    bar: Option<Rect>,
    link: Option<LinkEdit>,
    /// A selection to restore once the cell has the focus again.
    restore: Option<(usize, usize)>,
}

fn layout(text: &str, pal: &Palette, wrap: f32) -> LayoutJob {
    let base = Base { size: SIZE, weight: 400.0, color: pal.text, strike: false };
    let mut job = inline_job(text, &base, pal, wrap);
    // the look of a plain cell: the interface font and its own line height
    job.first_row_min_height = 0.0;
    for s in &mut job.sections {
        if s.format.font_id.size > 1.0 {
            if s.format.font_id.family != egui::FontFamily::Monospace {
                s.format.font_id.family = egui::FontFamily::Proportional;
            }
            s.format.line_height = None;
        }
    }
    job
}

/// A read-only rich text (board cards, list rows).
pub(super) fn label(ui: &mut Ui, text: &str, pal: &Palette) {
    let mut job = layout(text, pal, ui.available_width());
    for s in &mut job.sections {
        if s.format.font_id.size > 1.0 {
            s.format.font_id.size = 12.5;
            if s.format.color == pal.text {
                s.format.color = pal.text_secondary;
            }
        }
    }
    ui.label(job);
}

fn set_selection(ctx: &egui::Context, id: Id, (a, b): (usize, usize)) {
    let mut st = egui::text_edit::TextEditState::load(ctx, id).unwrap_or_default();
    st.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(a), CCursor::new(b))));
    st.store(ctx, id);
}

fn open(address: &str) {
    crate::app::open_external(&crate::rich::normalize_url(&address.replace("%20", " ")));
}

/// Draw the cell and its bar. Returns the new text when it changed.
pub(super) fn edit(ui: &mut Ui, id: Id, value: &str, width: f32, pal: &Palette, lang: Lang) -> Option<String> {
    let ctx = ui.ctx().clone();
    let key = id.with("rich");
    let mut state: State = ctx.data(|d| d.get_temp(key)).unwrap_or_default();
    let mut text = value.to_string();
    let focused = ctx.memory(|m| m.has_focus(id));
    let selection = |ctx: &egui::Context| {
        egui::text_edit::TextEditState::load(ctx, id)
            .and_then(|s| s.cursor.char_range())
            .map(|g| (g.primary.index.0.min(g.secondary.index.0), g.primary.index.0.max(g.secondary.index.0)))
    };
    let mut format = None;
    if focused {
        let typed = ctx.input(|i| {
            i.events.iter().any(|e| match e {
                egui::Event::Text(_) | egui::Event::Paste(_) | egui::Event::Cut => true,
                egui::Event::Key { pressed: true, modifiers, .. } => !modifiers.command,
                _ => false,
            })
        });
        state.clicked &= !typed;
        format = crate::rich::style_shortcut(&ctx).map(Format::Style);
        // ⌘K on a selection asks for a link address
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::K)) {
            state.link = Some(LinkEdit::new(&text, selection(&ctx)));
        }
    }
    if let Some(sel) = state.restore {
        set_selection(&ctx, id, sel);
        ctx.memory_mut(|m| m.request_focus(id));
        state.restore = None;
    }

    let mut layouter = |ui: &Ui, buf: &dyn egui::TextBuffer, wrap: f32| {
        let job = layout(buf.as_str(), pal, wrap);
        ui.fonts_mut(|f| f.layout_job(job))
    };
    // long text wraps onto several lines instead of being cut; Shift+Enter adds a line break
    let o = egui::TextEdit::multiline(&mut text)
        .id(id)
        .frame(egui::Frame::NONE)
        .desired_width(width)
        .desired_rows(1)
        .return_key(Some(egui::KeyboardShortcut::new(Modifiers::SHIFT, Key::Enter)))
        .hint_text(RichText::new(tr(lang, "empty")).color(pal.text_faint))
        .layouter(&mut layouter)
        .show(ui);
    paint_underlines(ui.painter(), &o, &text, pal, pal.text);
    note_caret_edges(ui, id, &o);
    let response = o.response.clone();
    if response.clicked() {
        state.clicked = true;
        state.link = None;
        // ⌘ click on a link opens it
        let at = o.cursor_range.map(|r| r.primary.index.0);
        if ctx.input(|i| i.modifiers.command) {
            if let Some((_, d0, d1)) = at.and_then(|at| crate::rich::link_target_at(&text, at)) {
                open(&text[d0..d1]);
            }
        }
    }

    // the bar: on a selection or a click, and as long as the pointer is on it
    let on_bar = state.bar.zip(ctx.input(|i| i.pointer.interact_pos())).is_some_and(|(r, p)| r.contains(p));
    if response.has_focus() {
        state.range = selection(&ctx).filter(|(a, b)| a != b || state.clicked);
    } else if !on_bar {
        state.range = None;
    }
    let mut changed = response.changed();
    let mut link_now = false;
    match state.range {
        Some((a, _)) if state.link.is_none() => {
            let under_caret = crate::rich::link_target_at(&text, a).map(|(_, d0, d1)| text[d0..d1].to_string());
            let options = BarOptions { fill: false, link: true, open: under_caret.is_some() };
            let (rect, action) =
                crate::rich::format_bar(&ctx, id.with("bar"), response.rect, &mut state.menu, options, pal, lang);
            state.bar = Some(rect);
            match action {
                Some(BarAction::Format(f)) => format = Some(f),
                Some(BarAction::Link) => link_now = true,
                Some(BarAction::OpenLink) => {
                    if let Some(address) = under_caret {
                        open(&address);
                    }
                }
                None => {}
            }
        }
        _ => {
            state.bar = None;
            state.menu = BarMenu::Closed;
        }
    }
    if link_now {
        state.link = Some(LinkEdit::new(&text, state.range));
        state.clicked = false;
        state.range = None;
        ctx.request_repaint();
    }
    if let Some(f) = format {
        let (new, sel) = crate::rich::apply(&text, state.range.or_else(|| selection(&ctx)), f);
        changed |= new != text;
        text = new;
        state.restore = sel;
        ctx.request_repaint();
    }
    if let Some(mut link) = state.link.take() {
        let pos = response.rect.left_bottom() + Vec2::new(0.0, 4.0);
        let (_, outcome) = crate::rich::link_field(&ctx, pos, &mut link.url, link.existing.is_some(), lang);
        match outcome {
            LinkOutcome::Typing => state.link = Some(link),
            LinkOutcome::Cancel => ctx.request_repaint(),
            LinkOutcome::Apply | LinkOutcome::Unlink => {
                if let Some(new) = link.apply_to(&text, outcome == LinkOutcome::Unlink) {
                    text = new;
                    changed = true;
                }
                ctx.request_repaint();
            }
        }
    }
    ctx.data_mut(|d| d.insert_temp(key, state));
    (changed && text != value).then_some(text)
}
