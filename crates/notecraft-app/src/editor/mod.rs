//! The block editor: renders a page's blocks, handles typing, the slash
//! menu, Markdown shortcuts, keyboard shortcuts, block selection, drag and
//! drop reordering and undo/redo. Anything that needs the workspace
//! (creating pages, picking files, navigating) is returned as an [`Action`].

use crate::i18n::{tr, Lang};
use crate::rich::{link_target_at, normalize_url, BarMenu, LinkEdit};
use crate::theme::{self, Palette};
use crate::widgets;
use eframe::egui::{
    self, text::CCursor, text::CCursorRange, text::LayoutJob, Align2, Color32, CornerRadius, FontId, Id, Key,
    KeyboardShortcut, Modifiers, Rect, RichText, Sense, Stroke, TextFormat, Ui, Vec2,
};
use notecraft_core::blocks::{self, Block, BlockKind, MAX_DEPTH};
use notecraft_core::database::ViewKind;
use notecraft_core::history::History;
use notecraft_core::inline;
use notecraft_core::DocId;
use slash_items::kind_for;
pub use slash_items::{filter_items, slash_query, SLASH_ITEMS};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;
use text_paint::{base_for, placeholder};
pub(crate) use text_paint::{inline_job, paint_underlines, Base};
use text_util::*;

/// Frames to wait before a delayed focus request is applied.
const FOCUS_DELAY_FRAMES: u64 = 3;

/// Where to put the cursor when focusing a block.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Caret {
    Start,
    End,
    At(usize),
    Select(usize, usize),
}

#[derive(Debug, Clone, PartialEq)]
pub enum SlashMode {
    Insert,
    TurnInto,
}

#[derive(Debug, Clone)]
pub struct Slash {
    pub block: u64,
    /// Char index of the `/` (Insert mode).
    pub start: usize,
    pub query: String,
    pub selected: usize,
    pub mode: SlashMode,
}

/// Opening a link written in a text: web and mail addresses go to the system, anything else is a file of the
/// workspace.
fn open_link(address: &str) -> Action {
    let url = normalize_url(&address.replace("%20", " "));
    if url.contains("://") || url.starts_with("mailto:") {
        Action::OpenUrl(url)
    } else {
        Action::OpenFile(url)
    }
}

/// Something the app must do with the workspace.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Navigate(DocId),
    /// A `[[mention]]` whose page does not exist yet.
    CreateMentioned(String),
    OpenUrl(String),
    OpenFile(String),
    /// Create a sub-page and put a link to it at `index` (replacing an empty block when `replace`).
    CreateSubpage {
        index: usize,
        replace: bool,
    },
    /// Make a task of the line on the board `db`.
    ToTask {
        block: u64,
        db: String,
    },
    /// Choose a page to link; insert `[[title]]` into `block` at char `at`.
    LinkToPage {
        block: u64,
        at: usize,
    },
    /// Choose a file; insert an image or file block at `index`.
    PickFile {
        index: usize,
        replace: bool,
        image: bool,
    },
    CreateDatabase {
        index: usize,
        replace: bool,
        kind: ViewKind,
    },
    /// Something asked on the card of a meeting block.
    Meeting(crate::meeting::MeetingAction),
    /// Solve the equation in this block, step by step.
    SolveEquation(u64),
    /// Pick a template page and insert its blocks here.
    InsertTemplate {
        index: usize,
        replace: bool,
    },
}

/// Today's date (or date and time) in the format of a `date_*` slash key, in the language of the app.
pub fn date_text(key: &str, fr: bool) -> String {
    const MONTHS_FR: [&str; 12] = [
        "janvier",
        "février",
        "mars",
        "avril",
        "mai",
        "juin",
        "juillet",
        "août",
        "septembre",
        "octobre",
        "novembre",
        "décembre",
    ];
    const MONTHS_EN: [&str; 12] = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    const DAYS_FR: [&str; 7] = ["lundi", "mardi", "mercredi", "jeudi", "vendredi", "samedi", "dimanche"];
    const DAYS_EN: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
    let now = jiff::ZonedDateTime::now();
    let (y, m, d) = (now.year(), now.month(), now.day());
    let mi = (m.clamp(1, 12) - 1) as usize;
    let wi = now.weekday().to_monday_zero_offset() as usize % 7;
    match key {
        "date_iso" => format!("{y}-{m:02}-{d:02}"),
        "date_long" if fr => format!("{d} {} {y}", MONTHS_FR[mi]),
        "date_long" => format!("{} {d}, {y}", MONTHS_EN[mi]),
        "date_full" if fr => format!("{} {d} {} {y}", DAYS_FR[wi], MONTHS_FR[mi]),
        "date_full" => format!("{}, {} {d}, {y}", DAYS_EN[wi], MONTHS_EN[mi]),
        "date_time" => format!("{d:02}.{m:02}.{y} {:02}:{:02}", now.hour(), now.minute()),
        _ => format!("{d:02}.{m:02}.{y}"),
    }
}

/// The second line of a slash menu entry: a date shows today's date in its format.
pub fn slash_desc(lang: Lang, key: &str) -> String {
    if key.starts_with("date_") {
        date_text(key, lang == Lang::Fr)
    } else {
        tr(lang, &format!("desc_{key}")).to_string()
    }
}

#[derive(Default)]
pub struct Output {
    pub changed: bool,
    pub actions: Vec<Action>,
}

/// What the editor needs to know about the outside world.
pub struct Env<'a> {
    pub pal: &'a Palette,
    pub lang: Lang,
    pub root: &'a Path,
    /// lowercased title → (doc, icon)
    pub titles: &'a HashMap<String, (DocId, String)>,
    /// Key of the document (for history and widget ids).
    pub key: &'a str,
    /// State of meeting recording and notes, for the card of a `/meeting` block.
    pub meeting: &'a crate::meeting::View,
    /// Titles of the databases a `/database` block can show.
    pub db_titles: &'a [String],
    /// Boards (id, title) a line can be sent to as a task; empty on a protected page.
    pub boards: &'a [(String, String)],
    /// Draws the database with this title inside the page (database id returned by the title lookup).
    pub embed: &'a dyn Fn(&mut Ui, u64, &str),
}

#[derive(Clone, PartialEq, Debug)]
struct DragBlock(u64);

#[derive(Debug, Clone)]
struct LinkCard {
    bid: u64,
    pos: egui::Pos2,
    url: String,
    caret: usize,
}

pub struct EditorState {
    /// The `date_*` slash key last used, for Cmd+Shift+D.
    pub date_key: &'static str,
    histories: HashMap<String, History<Vec<Block>>>,
    pub focus: Option<(u64, Caret)>,
    pub slash: Option<Slash>,
    /// Block chosen with Esc (block selection).
    pub selected: Option<u64>,
    /// Other end of a multi-block selection (Shift+Up/Down); `selected` is the moving end.
    sel_anchor: Option<u64>,
    focused_block: Option<u64>,
    /// Page titles found for bookmarks: (block, address, title).
    title_tx: std::sync::mpsc::Sender<(u64, String, String)>,
    title_rx: std::sync::mpsc::Receiver<(u64, String, String)>,
    /// Text read from pictures: (image block, lines).
    ocr_tx: std::sync::mpsc::Sender<(u64, Vec<String>)>,
    ocr_rx: std::sync::mpsc::Receiver<(u64, Vec<String>)>,
    /// The text each table is filtered by: (column, text), not saved with the page.
    table_filter: HashMap<u64, (usize, String)>,
    /// Address being typed in each empty bookmark block.
    bookmark_input: HashMap<u64, String>,
    at_first_row: bool,
    at_last_row: bool,
    /// Index of the block under the pointer (dropped files go after it).
    pub insert_hint: Option<usize>,
    /// Index of the block that holds (or last held) the text caret.
    caret_hint: Option<usize>,
    focus_age: u8,
    /// Image whose caption field is open (empty captions are hidden otherwise).
    caption_open: Option<u64>,
    /// Image bar of the last frame: (image block, rectangle), so it stays while the pointer is on it.
    img_bar: Option<(u64, Rect)>,
    /// The picture being cropped.
    crop: Option<crop::Crop>,
    /// First pointer position seen while files hover over the window, and whether it moved since:
    /// macOS sends no pointer moves during a drag from the Finder, so a stale position must not decide.
    hover_start: Option<Option<egui::Pos2>>,
    drop_by_pointer: bool,
    /// Heading to scroll to (clicked in a table of contents).
    toc_target: Option<u64>,
    /// Last text selection in a block: (block, start char, end char). Used by AI actions.
    pub last_selection: Option<(u64, usize, usize)>,
    /// Link being added with ⌘K: (block, start, end, URL typed so far).
    link_edit: Option<(u64, usize, usize, String)>,
    /// When editing an existing link: byte offsets in the block text of its label start, and of its
    /// address (start, end).
    link_replace: Option<(usize, usize, usize)>,
    /// Column to keep when an arrow key moves the caret into the neighbouring block:
    /// (block, x in the text, wants the last row, frame of the request).
    goal: Option<(u64, f32, bool, u64)>,
    caret_x: f32,
    frame: u64,
    /// Block where a mouse drag started (dragging into another block selects whole blocks).
    drag_origin: Option<u64>,
    /// A focus request held back a few frames: (block, caret, frame to apply it at).
    focus_later: Option<(u64, Caret, u64)>,
    /// Height of every row drawn so far (block id → points), so that rows far outside the window are skipped.
    heights: HashMap<u64, f32>,
    /// The page and width the heights were measured for.
    heights_for: (String, u32),
    /// Card shown under a link while the caret is inside it.
    link_card: Option<LinkCard>,
    card_rect: Option<Rect>,
    /// Formatting bar over a text selection: (block, start, end, screen position).
    fmt_bar: Option<(u64, usize, usize, egui::Pos2)>,
    /// The colour row of the formatting bar is open.
    fmt_colors: bool,
    /// The highlight colours of the format bar are shown.
    fmt_marks: bool,
    bar_rect: Option<Rect>,
    block_menu: Option<u64>,
    /// Sub-menu open next to the block menu: 1 = turn into, 2 = colour.
    menu_sub: u8,
    menu_query: String,
    /// Frame in which the block menu was opened (a click that opens it must not also close it).
    block_menu_frame: u64,
    icon_menu: Option<u64>,
    dismissed_slash: Option<(u64, usize)>,
    /// A table cell (block, row, column) that must take the keyboard focus.
    table_focus: Option<(u64, usize, usize)>,
    /// Selected cells of a simple table: block, anchor (row, column), head (row, column).
    table_sel: Option<TableSel>,
    /// Cell where the mouse went down (a drag to another cell selects the cells in between).
    table_press: Option<(u64, usize, usize)>,
    /// Last cell that had the keyboard focus (the anchor of a shift-click).
    table_last: Option<(u64, usize, usize)>,
    /// Text selected inside a cell (block, row, column, from, to), kept while the format bar is used.
    table_range: Option<(u64, usize, usize, usize, usize)>,
    /// Selection to put back in the cell that takes the focus next.
    table_range_set: Option<(usize, usize)>,
    /// Open palette of the table bar: 1 = text colour, 2 = cell fill.
    table_menu: BarMenu,
    /// Cell just clicked (and not typed in yet): the format bar shows for it without a selection.
    table_caret: Option<(u64, usize, usize)>,
    /// The table whose format bar is showing (the bar and its menu are shared by all tables of a page).
    table_bar_owner: Option<u64>,
    /// The link being added to or changed in a table cell: (block, row, column, link).
    table_link: Option<(u64, usize, usize, LinkEdit)>,
    table_bar_rect: Option<Rect>,
    /// Block, new kind, where its line starts in the block, and how many characters the shortcut took.
    pending_shortcut: Option<(u64, BlockKind, usize, usize)>,
    start: Instant,
}

impl Default for EditorState {
    fn default() -> Self {
        let (title_tx, title_rx) = std::sync::mpsc::channel();
        let (ocr_tx, ocr_rx) = std::sync::mpsc::channel();
        EditorState {
            date_key: "date_short",
            title_tx,
            title_rx,
            ocr_tx,
            ocr_rx,
            table_filter: HashMap::new(),
            bookmark_input: HashMap::new(),
            histories: HashMap::new(),
            focus: None,
            slash: None,
            selected: None,
            sel_anchor: None,
            focused_block: None,
            at_first_row: true,
            at_last_row: true,
            insert_hint: None,
            caret_hint: None,
            focus_age: 0,
            caption_open: None,
            img_bar: None,
            crop: None,
            hover_start: None,
            drop_by_pointer: false,
            toc_target: None,
            last_selection: None,
            link_edit: None,
            link_replace: None,
            goal: None,
            caret_x: 0.0,
            frame: 0,
            drag_origin: None,
            focus_later: None,
            heights: HashMap::new(),
            heights_for: (String::new(), 0),
            link_card: None,
            card_rect: None,
            fmt_bar: None,
            fmt_colors: false,
            fmt_marks: false,
            bar_rect: None,
            block_menu: None,
            menu_sub: 0,
            menu_query: String::new(),
            block_menu_frame: 0,
            icon_menu: None,
            dismissed_slash: None,
            table_focus: None,
            table_sel: None,
            table_press: None,
            table_last: None,
            table_range: None,
            table_range_set: None,
            table_menu: BarMenu::Closed,
            table_caret: None,
            table_bar_owner: None,
            table_link: None,
            table_bar_rect: None,
            pending_shortcut: None,
            start: Instant::now(),
        }
    }
}

const MERMAID_SAMPLE: &str =
    "graph TD\n  A[Start] --> B{Choice}\n  B -->|yes| C[Done]\n  B -->|no| D[Retry]\n  D --> B";

/// A laid out formula or diagram, kept between frames and rebuilt only when its text
/// (or the screen scale) changes, so a page with many of them stays smooth.
fn cached_layout<T: Send + Sync + 'static>(
    ctx: &egui::Context,
    id: Id,
    text: &str,
    build: impl FnOnce() -> T,
) -> Arc<T> {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut h);
    ctx.pixels_per_point().to_bits().hash(&mut h);
    let key = h.finish();
    if let Some((k, v)) = ctx.data(|d| d.get_temp::<(u64, Arc<T>)>(id)) {
        if k == key {
            return v;
        }
    }
    let v = Arc::new(build());
    ctx.data_mut(|d| d.insert_temp(id, (key, v.clone())));
    v
}

/// The drawn diagram above a Mermaid code block (flowcharts only; other types stay plain code).
fn mermaid_view(ui: &mut Ui, bid: u64, src: &str, pal: &Palette, lang: Lang) {
    let drawn = cached_layout(ui.ctx(), Id::unique(("nc-mermaid-layout", bid)), src, || {
        crate::mermaid_more::prepare(ui.painter(), src)
    });
    let Some(drawn) = drawn.as_ref().as_ref() else {
        ui.label(RichText::new(tr(lang, "mermaid_hint")).size(12.0).color(pal.text_faint));
        return;
    };
    let avail = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(avail, drawn.size().y + 4.0), Sense::hover());
    // centred when it fits, clipped to the block when it is wider
    let origin = egui::pos2((rect.center().x - drawn.size().x / 2.0).max(rect.min.x), rect.min.y);
    let painter = ui.painter().with_clip_rect(rect);
    let colors = crate::mermaid::Colors {
        ink: pal.text,
        fill: pal.bg,
        line: pal.text_secondary,
        soft: pal.text_secondary,
        bg: pal.code_bg,
    };
    drawn.draw(&painter, origin, &colors);
}

// ------------------------------------------------------------ text helpers

pub fn insert_at_char(s: &str, at: usize, ins: &str) -> String {
    let a = inline::char_offset_to_byte(s, at);
    format!("{}{}{}", &s[..a], ins, &s[a..])
}

/// A small text menu without frame: the current choice and a caret, the other choices when opened.
fn quiet_menu(
    ui: &mut Ui,
    pal: &theme::Palette,
    label: &str,
    items: &[(String, String)],
    current: &str,
    tip: &str,
) -> Option<String> {
    let mut pick = None;
    ui.scope(|ui| {
        let w = &mut ui.visuals_mut().widgets;
        w.inactive.weak_bg_fill = Color32::TRANSPARENT;
        w.inactive.bg_stroke = Stroke::NONE;
        let r = ui.menu_button(RichText::new(format!("{label} \u{25be}")).size(13.0).color(pal.text_secondary), |ui| {
            for (id, l) in items {
                if ui.selectable_label(current == id, l).clicked() {
                    pick = Some(id.clone());
                    ui.close();
                }
            }
        });
        r.response.on_hover_text(tip);
    });
    pick
}

/// Selected cells of a table: block, anchor and head as (row, column).
type TableSel = (u64, (usize, usize), (usize, usize));

/// Where a block is drawn: its index in the page, the width of its text and the environment.
struct BlockCx<'a> {
    i: usize,
    width: f32,
    env: &'a Env<'a>,
}

/// Where a block drawing function reports what happened (deferred edits and the output of the editor).
struct Sink<'a> {
    deferred: &'a mut Vec<Deferred>,
    out: &'a mut Output,
}

#[derive(Debug)]
struct RowCtx {
    selected_range: Option<(usize, usize)>,
    dragging: bool,
    gutter: f32,
    hidden: Vec<bool>,
}

enum Deferred {
    AddColumn(usize),
    UnwrapColumns(usize),
    ToggleCheck(usize),
    ToggleOpen(usize),
    Shortcut(usize, BlockKind, usize, usize),
    PlusAfter(usize),
    AppendParagraph,
    SetCalloutIcon(usize, String),
    Slash(usize, &'static str),
    TurnInto(usize, &'static str),
    ToTask(usize, String),
    Delete(usize),
    /// Block, colour name (empty to clear), and whether it is the background.
    SetColor(usize, String, bool),
    Duplicate(usize),
    Move(usize, bool),
    Open(String),
}

// ------------------------------------------------------------------- editor

/// When block `i` belongs to a callout (as a child or grandchild): the callout's index, and whether `i` ends the group.
fn callout_group(blocks: &[Block], i: usize) -> Option<(usize, bool)> {
    let mut cur = i;
    let callout = loop {
        let d = blocks[cur].depth;
        if d == 0 {
            return None;
        }
        let parent = (0..cur).rev().find(|&j| blocks[j].depth < d)?;
        if matches!(blocks[parent].kind, BlockKind::Callout { .. }) {
            break parent;
        }
        cur = parent;
    };
    let cd = blocks[callout].depth;
    let last = blocks.get(i + 1).is_none_or(|b| b.depth <= cd);
    Some((callout, last))
}

impl EditorState {
    fn now_ms(&self) -> u128 {
        self.start.elapsed().as_millis()
    }

    fn history(&mut self, key: &str) -> &mut History<Vec<Block>> {
        self.histories.entry(key.to_string()).or_default()
    }

    /// Record the state before a change (structural changes get their own step).
    pub fn record(&mut self, key: &str, before: &[Block], group: Option<&str>) {
        let now = self.now_ms();
        self.history(key).record(&before.to_vec(), group, now);
    }

    pub fn undo(&mut self, key: &str, blocks: &mut Vec<Block>) -> bool {
        let cur = blocks.clone();
        if let Some(prev) = self.history(key).undo(&cur) {
            *blocks = prev;
            self.slash = None;
            self.focus_after_history(&cur, blocks);
            return true;
        }
        false
    }

    pub fn redo(&mut self, key: &str, blocks: &mut Vec<Block>) -> bool {
        let cur = blocks.clone();
        if let Some(next) = self.history(key).redo(&cur) {
            *blocks = next;
            self.slash = None;
            self.focus_after_history(&cur, blocks);
            return true;
        }
        false
    }

    /// After undo/redo, put the caret in the block that changed.
    /// Asks for the caret in a block on the next frame. Every focus change in the
    /// editor goes through this and its two siblings, so the bookkeeping that
    /// keeps a pending request from lingering lives in one place.
    pub(super) fn request_focus(&mut self, block: u64, caret: Caret) {
        self.focus = Some((block, caret));
        self.focus_age = 0;
    }

    /// Like [`Self::request_focus`], but a few frames later: right after a
    /// click egui takes the focus back, so an immediate request would be lost.
    pub(super) fn request_focus_later(&mut self, block: u64, caret: Caret) {
        self.focus_later = Some((block, caret, self.frame + FOCUS_DELAY_FRAMES));
    }

    /// Drops any pending focus request.
    pub(super) fn clear_focus(&mut self) {
        self.focus = None;
        self.focus_age = 0;
    }

    fn focus_after_history(&mut self, before: &[Block], after: &[Block]) {
        let changed = after.iter().find(|b| !before.iter().any(|o| o == *b)).or_else(|| after.last());
        if let Some(b) = changed {
            if b.kind.has_rich_text() || matches!(b.kind, BlockKind::Code { .. }) {
                self.request_focus(b.id, Caret::End);
            }
        }
    }

    /// Insert text into a block at a char position (used after "Link to page").
    pub fn insert_text(&mut self, key: &str, blocks: &mut [Block], block: u64, at: usize, text: &str) -> bool {
        let before = blocks.to_vec();
        if let Some(b) = blocks.iter_mut().find(|b| b.id == block) {
            let at = at.min(char_len(&b.text));
            b.text = insert_at_char(&b.text, at, text);
            self.request_focus(block, Caret::At(at + char_len(text)));
            self.record(key, &before, None);
            return true;
        }
        false
    }

    pub fn focus_first(&mut self, blocks: &[Block]) {
        if let Some(b) = blocks.iter().find(|b| b.kind.has_rich_text()) {
            self.request_focus(b.id, Caret::Start);
        }
    }

    /// Drop the undo steps of one document, or of all of them: they hold its text.
    pub fn forget_history(&mut self, key: Option<&str>) {
        match key {
            Some(k) => {
                self.histories.remove(k);
            }
            None => self.histories.clear(),
        }
    }

    pub fn reset_for_doc(&mut self) {
        self.slash = None;
        self.selected = None;
        self.sel_anchor = None;
        self.focused_block = None;
        self.block_menu = None;
        self.icon_menu = None;
    }

    /// Show the editor. `blocks` is edited in place.
    pub fn show(&mut self, ui: &mut Ui, blocks: &mut Vec<Block>, env: &Env) -> Output {
        let mut out = Output::default();
        if blocks.is_empty() {
            blocks.push(Block::paragraph(""));
        }
        let ctx = ui.ctx().clone();
        self.frame = ctx.cumulative_frame_nr();
        while let Ok((bid, url, title)) = self.title_rx.try_recv() {
            if let Some(b) = blocks.iter_mut().find(|b| b.id == bid) {
                if matches!(&b.kind, BlockKind::Bookmark { url: u } if *u == url) {
                    b.text = title;
                    out.changed = true;
                }
            }
        }
        if self.crop_window(&ctx, blocks, env) {
            out.changed = true;
        }
        // text read from a picture lands right below it, a line per paragraph
        while let Ok((bid, lines)) = self.ocr_rx.try_recv() {
            if let Some(at) = blocks.iter().position(|b| b.id == bid) {
                let before = blocks.to_vec();
                for (k, line) in lines.iter().filter(|l| !l.trim().is_empty()).enumerate() {
                    blocks.insert(at + 1 + k, Block::paragraph(line.trim()));
                }
                if blocks.len() != before.len() {
                    self.record(env.key, &before, None);
                    out.changed = true;
                }
            }
        }
        // Esc in the slash menu: close it, keep the text and keep the caret in
        // the block (even if egui already released the focus for Escape).
        if let Some(slash) = self.slash.clone() {
            if slash.mode == SlashMode::Insert && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
                self.dismissed_slash = Some((slash.block, slash.start));
                self.slash = None;
                if let Some(b) = blocks.iter().find(|b| b.id == slash.block) {
                    let caret = cursor_range(&ctx, text_id(b.id)).map(|c| c.1).unwrap_or(char_len(&b.text));
                    self.request_focus(b.id, Caret::At(caret));
                }
            }
        }
        // egui moves the focus on its own when an arrow key arrives while no field has it, which would
        // undo a caret placed in the same frame; so the caret is placed a few frames later
        if let Some((b, c, at)) = self.focus_later {
            if self.frame >= at {
                self.request_focus(b, c);
                self.focus_later = None;
            }
            ctx.request_repaint();
        }
        let focused_idx = self
            .focused_block
            .filter(|b| ctx.memory(|m| m.has_focus(text_id(*b))))
            .and_then(|b| blocks.iter().position(|x| x.id == b));
        if focused_idx.is_none() {
            self.focused_block = None;
            if self.slash.as_ref().is_some_and(|s| s.mode == SlashMode::Insert) {
                self.slash = None;
            }
        }
        if focused_idx.is_some() {
            self.caret_hint = focused_idx;
        }
        if let Some(i) = focused_idx {
            self.handle_keys(&ctx, blocks, i, env, &mut out);
        } else if self.selected.is_some() {
            self.handle_selection_keys(&ctx, blocks, env, &mut out);
        }

        let selected_range = self.selected_range(blocks);
        let hidden = blocks::hidden_by_toggles(blocks);
        let mut rects: Vec<(usize, Rect)> = Vec::new();
        let mut deferred: Vec<Deferred> = Vec::new();
        let full_width = ui.available_width();
        let marker = (env.key.to_string(), full_width.round() as u32);
        if self.heights_for != marker {
            self.heights.clear();
            self.heights_for = marker;
        }
        let gutter = 46.0;
        let dragging = egui::DragAndDrop::has_payload_of_type::<DragBlock>(&ctx);

        let rc = RowCtx { selected_range, dragging, gutter, hidden };
        let mut i = 0;
        while i < blocks.len() {
            if rc.hidden[i] {
                i += 1;
                continue;
            }
            if let Some((end, firsts)) = blocks::column_layout(blocks, i) {
                self.show_columns(
                    ui,
                    blocks,
                    i,
                    end,
                    &firsts,
                    full_width,
                    &rc,
                    env,
                    &mut rects,
                    &mut deferred,
                    &mut out,
                );
                i = end + 1;
                continue;
            }
            // rows far outside the window are not drawn again: a long page keeps a short frame time
            let view = ui.clip_rect().expand2(Vec2::new(0.0, 900.0));
            let before = ui.cursor().min.y;
            let known = self.heights.get(&blocks[i].id).copied();
            match known {
                Some(h) if self.can_skip_row(blocks, i, &rc) && (before + h < view.min.y || before > view.max.y) => {
                    ui.add_space(h.max(0.0));
                    let r =
                        Rect::from_min_size(egui::pos2(ui.min_rect().min.x, before), Vec2::new(full_width, h.max(1.0)));
                    rects.push((i, r));
                }
                _ => {
                    self.show_row(ui, blocks, i, full_width, &rc, env, &mut rects, &mut deferred, &mut out);
                    self.heights.insert(blocks[i].id, ui.cursor().min.y - before);
                }
            }
            i += 1;
        }

        // click below the last block: focus it or add a paragraph
        let rest = ui.available_rect_before_wrap();
        let tail = Rect::from_min_size(rest.min, Vec2::new(full_width, 160.0));
        let tail_resp = ui.allocate_rect(tail, Sense::click());
        if tail_resp.clicked() {
            match blocks.last() {
                Some(b) if b.kind == BlockKind::Paragraph && b.text.is_empty() => self.request_focus(b.id, Caret::End),
                _ => deferred.push(Deferred::AppendParagraph),
            }
        }

        // drag and drop of blocks: between two blocks, or on the right edge of one to make columns
        if let Some(payload) = egui::DragAndDrop::payload::<DragBlock>(&ctx) {
            if let Some(pointer) = ctx.pointer_interact_pos() {
                let from_idx = blocks.iter().position(|b| b.id == payload.0);
                let moving =
                    from_idx.map(|f| self.multi_range(blocks, f).unwrap_or((f, blocks::subtree_end(blocks, f))));
                // the right edge of a block (a column's edge in columns) is a side drop
                let side = rects
                    .iter()
                    .find(|(_, r)| {
                        pointer.y >= r.min.y
                            && pointer.y <= r.max.y
                            && pointer.x >= r.max.x - 80.0
                            && pointer.x <= r.max.x + 10.0
                    })
                    .map(|(i, r)| (*i, *r))
                    .filter(|(i, _)| {
                        moving.is_some_and(|(a, b)| !(a..b).contains(i))
                            && !matches!(
                                blocks[*i].kind,
                                BlockKind::ColumnsStart | BlockKind::ColumnBreak | BlockKind::ColumnsEnd
                            )
                            && !moving.is_some_and(|(a, b)| b - a > 1)
                    });
                let target =
                    rects.iter().find(|(_, r)| pointer.y < r.center().y).map(|(i, _)| *i).unwrap_or(blocks.len());
                if let Some((_, r)) = side {
                    ui.painter().line_segment(
                        [egui::pos2(r.max.x - 2.0, r.min.y), egui::pos2(r.max.x - 2.0, r.max.y)],
                        Stroke::new(3.0, env.pal.drop),
                    );
                } else {
                    let y = rects
                        .iter()
                        .find(|(i, _)| *i == target)
                        .map(|(_, r)| r.min.y - 1.0)
                        .or_else(|| rects.last().map(|(_, r)| r.max.y + 1.0))
                        .unwrap_or(pointer.y);
                    let x0 = rects.first().map(|(_, r)| r.min.x + gutter).unwrap_or(pointer.x);
                    ui.painter().line_segment(
                        [egui::pos2(x0, y), egui::pos2(x0 + full_width - gutter, y)],
                        Stroke::new(3.0, env.pal.drop),
                    );
                }
                ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
                if ctx.input(|i| i.pointer.any_released()) {
                    if let Some(from) = from_idx {
                        let before = blocks.clone();
                        let multi = self.multi_range(blocks, from);
                        let mut moved = None;
                        if let Some((onto, _)) = side {
                            moved = blocks::drop_beside(blocks, from, onto);
                        } else if let Some((lo, hi)) = multi {
                            blocks::move_range(blocks, lo, hi, target);
                            blocks::tidy_columns(blocks);
                        } else {
                            let at = blocks::move_block(blocks, from, target);
                            blocks::tidy_columns(blocks);
                            moved = blocks.get(at).map(|b| b.id);
                        }
                        if *blocks != before {
                            self.record(env.key, &before, None);
                            out.changed = true;
                            if multi.is_none() {
                                self.sel_anchor = None;
                                self.selected = moved;
                            }
                        }
                    }
                    egui::DragAndDrop::clear_payload(&ctx);
                }
            }
        }

        if let Some((bid, kind, line, strip)) = self.pending_shortcut.take() {
            if let Some(i) = blocks.iter().position(|b| b.id == bid) {
                deferred.push(Deferred::Shortcut(i, kind, line, strip));
            }
        }
        // files being dragged over the window: a line shows where they will land (after the block under the
        // pointer once it moves, otherwise after the block with the caret)
        let hovering_files = ctx.input(|i| !i.raw.hovered_files.is_empty());
        if hovering_files {
            let pos = ctx.input(|i| i.pointer.hover_pos());
            match self.hover_start {
                None => {
                    self.hover_start = Some(pos);
                    self.drop_by_pointer = false;
                }
                Some(p0) => {
                    if p0 != pos {
                        self.drop_by_pointer = true;
                    }
                }
            }
        } else if ctx.input(|i| i.raw.dropped_files.is_empty()) {
            self.hover_start = None;
        }
        if hovering_files {
            let last = blocks.len().saturating_sub(1);
            let at = self.drop_hint().unwrap_or(last).min(last);
            if let Some((_, r)) = rects.iter().find(|(j, _)| *j == at).or(rects.last()) {
                let y = r.max.y + 2.0;
                let x0 = r.min.x + gutter;
                let stroke = Stroke::new(2.5, env.pal.accent);
                ui.painter().hline(x0..=r.max.x, y, stroke);
                ui.painter().circle_filled(egui::pos2(x0, y), 4.0, env.pal.accent);
                ui.painter().text(
                    egui::pos2(x0 + 10.0, y + 4.0),
                    Align2::LEFT_TOP,
                    tr(env.lang, "drop_here"),
                    FontId::proportional(12.0),
                    env.pal.accent,
                );
            }
        }
        if self.slash.is_some() {
            self.slash_menu_ui(&ctx, blocks, &rects, env, &mut deferred);
        }
        self.drag_across_blocks(&ctx, blocks, &rects);
        if self.link_edit.is_some() {
            self.link_popup(&ctx, blocks, &rects, env, &mut out);
        } else {
            let over = |r: Option<Rect>| {
                r.is_some_and(|r| ctx.input(|i| i.pointer.hover_pos()).is_some_and(|p| r.expand(6.0).contains(p)))
            };
            if self.focused_block.is_none() {
                if !over(self.bar_rect) {
                    self.fmt_bar = None;
                }
                if !over(self.card_rect) {
                    self.link_card = None;
                }
            }
            if self.slash.is_none() {
                self.fmt_bar_ui(&ctx, blocks, env);
            }
            self.link_card_ui(&ctx, blocks, env, &mut out);
        }

        for d in deferred {
            self.apply_deferred(blocks, d, env, &mut out);
        }
        // a focus request made in this frame (the new line after Enter) is applied when its block is drawn,
        // which can be next frame: without a repaint, the next key would still go to the old block
        // (given up after a few frames: a block that draws no text field must not keep the loop running)
        if self.focus.is_some_and(|(b, _)| blocks.iter().any(|x| x.id == b)) {
            self.focus_age += 1;
            if self.focus_age > 8 {
                self.clear_focus();
                self.focus_age = 0;
            } else {
                ctx.request_repaint();
            }
        } else {
            self.focus_age = 0;
        }
        out
    }

    // -------------------------------------------------------------- one block

    /// Block after which dropped files go: the one under the pointer if it moved during the drag,
    /// otherwise the one with the caret.
    pub fn drop_hint(&self) -> Option<usize> {
        if self.drop_by_pointer {
            self.insert_hint.or(self.caret_hint)
        } else {
            self.caret_hint.or(self.insert_hint)
        }
    }
}

mod block_ui;
mod callout;
mod crop;
mod floating;
mod helpers;
mod image_block;
mod keys;
mod meeting_card;
mod meeting_setup;
mod menus;
mod richpaste;
mod rows;
mod selection;
mod simple;
mod slash_items;
mod table;
mod text_paint;
mod text_util;
pub use helpers::human_size;
use helpers::number_label;

/// Title of the page a block presents as a link of its own: a line, a callout, a quote or a list item that holds only
/// `[[Title]]`, possibly after an emoji. A mention inside a sentence or a table does not count.
pub(crate) fn page_link_title(b: &Block) -> Option<&str> {
    if matches!(b.kind, BlockKind::Code { .. } | BlockKind::Table) {
        return None;
    }
    let start = b.text.find("[[")?;
    b.text[..start].chars().all(|c| !c.is_alphanumeric() && c != '|').then(|| sole_mention(&b.text[start..])).flatten()
}

#[cfg(test)]
mod tests;

/// Pixel size of an image file, read from its header only and cached.
pub(crate) fn image_dims(path: &std::path::Path) -> Option<(u32, u32)> {
    use std::cell::RefCell;
    use std::collections::HashMap;
    thread_local! {
        static DIMS: RefCell<HashMap<std::path::PathBuf, Option<(u32, u32)>>> = RefCell::new(HashMap::new());
    }
    DIMS.with(|c| {
        *c.borrow_mut()
            .entry(path.to_path_buf())
            .or_insert_with(|| image::image_dimensions(path).ok().filter(|(w, h)| *w > 0 && *h > 0))
    })
}
