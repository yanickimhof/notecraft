//! Rendering a page to HTML and Word (.docx) here; the PDF layout lives in `pdf.rs`.
//!
//! All three share one intermediate list of [`Item`]s built from the blocks, so a
//! new block kind is handled in one place.

use crate::blocks::{Block, BlockKind};
use crate::inline::{self, Style};

/// Output formats offered by the app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Html,
    Docx,
    Pdf,
}

impl Format {
    pub fn extension(self) -> &'static str {
        match self {
            Format::Html => "html",
            Format::Docx => "docx",
            Format::Pdf => "pdf",
        }
    }
}

/// Render `blocks` in `format`. `read_asset` returns the bytes of a workspace relative file (images).
pub fn render(format: Format, title: &str, blocks: &[Block], read_asset: &dyn Fn(&str) -> Option<Vec<u8>>) -> Vec<u8> {
    match format {
        Format::Html => to_html(title, blocks, read_asset).into_bytes(),
        Format::Docx => to_docx(title, blocks, read_asset),
        Format::Pdf => crate::pdf::to_pdf(title, blocks, read_asset),
    }
}

// ---------------------------------------------------------------------------
// intermediate form

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Marker {
    None,
    Bullet,
    Num(u32),
    Todo(bool),
    Toggle,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Kind {
    Para,
    Heading(u8),
    Quote,
    Callout(String),
    Code(String),
    Divider,
    Image(String),
    File,
    /// A table as rows of cells; the first row is the header.
    Table(Vec<Vec<Cell>>),
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Cell {
    /// Fill colour name.
    pub(crate) fill: Option<String>,
    pub(crate) runs: Vec<Run>,
    /// Columns covered: 1 for an ordinary cell, 0 for one hidden under a merged cell on its left.
    pub(crate) span: usize,
    /// Hidden under the cell above it (a vertical merge).
    pub(crate) under: bool,
    /// Rows merged below this cell into it.
    pub(crate) down: usize,
    /// The row below holds a cell merged into this one.
    pub(crate) merged_below: bool,
}

impl Cell {
    /// A cell that draws nothing of its own: covered from the left or from above.
    pub(crate) fn hidden(&self) -> bool {
        self.span == 0 || self.under
    }
}

/// The rows of a table block with their merges: horizontal (`span`) and vertical (`under`, `down`).
pub(crate) fn table_rows(text: &str) -> Vec<Vec<Cell>> {
    let grid = crate::blocks::table_cells(text);
    let mut rows: Vec<Vec<Cell>> = grid
        .iter()
        .enumerate()
        .map(|(r, row)| {
            row.iter()
                .enumerate()
                .map(|(c, raw)| {
                    let (fill, body) = crate::inline::split_fill(raw);
                    let under = crate::inline::is_under(raw);
                    let down = if under {
                        0
                    } else {
                        grid[r + 1..]
                            .iter()
                            .take_while(|below| below.get(c).is_some_and(|b| crate::inline::is_under(b)))
                            .count()
                    };
                    Cell {
                        fill: fill.map(str::to_string),
                        runs: if under { Vec::new() } else { runs_of(body) },
                        span: crate::inline::span_of(raw),
                        under,
                        down,
                        merged_below: grid
                            .get(r + 1)
                            .and_then(|n| n.get(c))
                            .is_some_and(|b| crate::inline::is_under(b)),
                    }
                })
                .collect()
        })
        .collect();
    // a cell merged into the one above takes its fill, so the merged area looks like one cell
    for r in 1..rows.len() {
        for c in 0..rows[r].len() {
            if rows[r][c].under {
                let fill = rows[r - 1].get(c).and_then(|above| above.fill.clone());
                rows[r][c].fill = fill;
            }
        }
    }
    rows
}

/// Relative width of each column, from the longest text it holds (within bounds, so none gets crushed).
pub(crate) fn column_weights(rows: &[Vec<Cell>]) -> Vec<f32> {
    let cols = rows.iter().map(Vec::len).max().unwrap_or(0);
    (0..cols)
        .map(|c| {
            let longest = rows
                .iter()
                .filter_map(|r| r.get(c))
                .filter(|cell| cell.span == 1)
                .map(|cell| cell.runs.iter().map(|r| r.text.chars().count()).sum::<usize>())
                .max()
                .unwrap_or(0);
            longest.clamp(8, 40) as f32
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Run {
    pub(crate) text: String,
    pub(crate) style: Style,
}

#[derive(Debug, Clone)]
pub(crate) struct Item {
    pub(crate) kind: Kind,
    pub(crate) marker: Marker,
    pub(crate) depth: u8,
    pub(crate) runs: Vec<Run>,
    pub(crate) color: String,
}

pub(crate) fn runs_of(text: &str) -> Vec<Run> {
    inline::parse(text)
        .into_iter()
        .filter(|s| !s.marker)
        .map(|s| Run { text: text[s.range].to_string(), style: s.style })
        .collect()
}

fn plain(text: &str) -> Vec<Run> {
    vec![Run { text: text.to_string(), style: Style::default() }]
}

pub(crate) fn items(blocks: &[Block]) -> Vec<Item> {
    let mut counters: Vec<u32> = Vec::new();
    let mut out = Vec::new();
    for b in blocks {
        if b.kind == BlockKind::Toc {
            // the table of contents becomes an indented list of the headings
            for h in blocks {
                if let BlockKind::Heading(l) = h.kind {
                    let l = l.clamp(1, 3);
                    out.push(Item {
                        kind: Kind::Para,
                        marker: Marker::None,
                        depth: l - 1,
                        runs: runs_of(&h.text),
                        color: String::new(),
                    });
                }
            }
            continue;
        }
        if matches!(b.kind, BlockKind::ColumnsStart | BlockKind::ColumnBreak | BlockKind::ColumnsEnd) {
            continue;
        }
        if b.kind == BlockKind::Equation {
            out.push(Item {
                kind: Kind::Code(String::new()),
                marker: Marker::None,
                depth: b.depth,
                runs: plain(&b.text),
                color: String::new(),
            });
            continue;
        }
        if let BlockKind::Bookmark { url } = &b.kind {
            let label = if b.text.is_empty() { url.clone() } else { format!("{} ({url})", b.text) };
            out.push(Item {
                kind: Kind::Para,
                marker: Marker::None,
                depth: b.depth,
                runs: plain(&label),
                color: String::new(),
            });
            continue;
        }
        if b.kind == BlockKind::Table {
            let rows = table_rows(&b.text);
            out.push(Item {
                kind: Kind::Table(rows),
                marker: Marker::None,
                depth: b.depth,
                runs: Vec::new(),
                color: String::new(),
            });
            continue;
        }
        let d = b.depth as usize;
        counters.truncate(d + 1);
        if matches!(b.kind, BlockKind::Numbered) {
            counters.resize(d + 1, 0);
            counters[d] += 1;
        } else if counters.len() > d {
            counters.truncate(d);
        }
        let marker = match &b.kind {
            BlockKind::Bulleted => Marker::Bullet,
            BlockKind::Numbered => Marker::Num(counters[d]),
            BlockKind::Todo { checked } => Marker::Todo(*checked),
            BlockKind::Toggle { .. } => Marker::Toggle,
            _ => Marker::None,
        };
        let kind = match &b.kind {
            BlockKind::Heading(l) => Kind::Heading((*l).clamp(1, 3)),
            BlockKind::Quote => Kind::Quote,
            BlockKind::Callout { icon } => Kind::Callout(icon.clone()),
            BlockKind::Code { lang } => Kind::Code(lang.clone()),
            BlockKind::Divider => Kind::Divider,
            BlockKind::Image { path } => Kind::Image(path.clone()),
            BlockKind::File { .. } => Kind::File,
            _ => Kind::Para,
        };
        let runs = match &kind {
            Kind::Code(_) | Kind::Divider => plain(&b.text),
            _ => runs_of(&b.text),
        };
        out.push(Item { kind, marker, depth: b.depth, runs, color: b.color.clone() });
    }
    out
}

pub(crate) fn escape(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            c if (c as u32) < 32 && c != '\n' && c != '\t' => {}
            c => o.push(c),
        }
    }
    o
}

// ---------------------------------------------------------------------------
// HTML

pub(crate) fn css_color(name: &str) -> Option<(&'static str, bool)> {
    let (bg, base) = match name.strip_prefix("bg-") {
        Some(n) => (true, n),
        None => (false, name),
    };
    let hex = match (base, bg) {
        ("gray", false) => "#787774",
        ("brown", false) => "#9f6b53",
        ("orange", false) => "#d9730d",
        ("yellow", false) => "#cb912f",
        ("green", false) => "#448361",
        ("blue", false) => "#337ea9",
        ("purple", false) => "#9065b0",
        ("pink", false) => "#c14f8a",
        ("red", false) => "#d44c47",
        ("gray", true) => "#f1f1ef",
        ("brown", true) => "#f4eeee",
        ("orange", true) => "#fbecdd",
        ("yellow", true) => "#fbf3db",
        ("green", true) => "#edf3ec",
        ("blue", true) => "#e7f3f8",
        ("purple", true) => "#f6f3f9",
        ("pink", true) => "#faf1f5",
        ("red", true) => "#fdebec",
        _ => return None,
    };
    Some((hex, bg))
}

/// Text and background colour (hex) of a block colour, which may carry both (`red bg-blue`).
pub(crate) fn css_colors(name: &str) -> (Option<&'static str>, Option<&'static str>) {
    let (mut text, mut bg) = (None, None);
    for part in name.split_whitespace() {
        if let Some((hex, is_bg)) = css_color(part) {
            if is_bg {
                bg = Some(hex);
            } else {
                text = Some(hex);
            }
        }
    }
    (text, bg)
}

/// Links that run code or read local files when opened: never written into an exported page.
fn has_script_scheme(url: &str) -> bool {
    let clean: String =
        url.chars().filter(|c| !c.is_control() && !c.is_whitespace()).collect::<String>().to_ascii_lowercase();
    ["javascript:", "vbscript:", "data:", "file:"].iter().any(|s| clean.starts_with(s))
}

fn html_runs(runs: &[Run]) -> String {
    let mut o = String::new();
    for r in runs {
        let mut s = escape(&r.text).replace('\n', "<br>");
        let st = &r.style;
        if st.code {
            s = format!("<code>{s}</code>");
        }
        if st.bold {
            s = format!("<strong>{s}</strong>");
        }
        if st.italic {
            s = format!("<em>{s}</em>");
        }
        if st.underline {
            s = format!("<u>{s}</u>");
        }
        if st.strike {
            s = format!("<s>{s}</s>");
        }
        if let Some((hex, false)) = st.color.as_deref().and_then(css_color) {
            s = format!("<span style=\"color:{hex}\">{s}</span>");
        }
        if let Some(hex) = st.mark.as_deref().and_then(|m| crate::inline::highlight_hex(m, false)) {
            s = format!("<mark style=\"background:{hex};color:inherit\">{s}</mark>");
        }
        if let Some(url) = st.link.as_deref().filter(|u| !has_script_scheme(u)) {
            s = format!("<a href=\"{}\">{s}</a>", escape(url));
        } else if st.mention.is_some() {
            s = format!("<span class=\"mention\">{s}</span>");
        }
        o.push_str(&s);
    }
    o
}

fn mime_of(path: &str) -> &'static str {
    match path.rsplit('.').next().map(str::to_ascii_lowercase).as_deref() {
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("svg") => "image/svg+xml",
        _ => "application/octet-stream",
    }
}

pub fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut o = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n =
            (u32::from(c[0]) << 16) | (u32::from(*c.get(1).unwrap_or(&0)) << 8) | u32::from(*c.get(2).unwrap_or(&0));
        o.push(T[(n >> 18) as usize & 63] as char);
        o.push(T[(n >> 12) as usize & 63] as char);
        o.push(if c.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        o.push(if c.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    o
}

/// The blocks as HTML elements, without the page around them (for the clipboard and emails).
pub fn html_body(blocks: &[Block], read_asset: &dyn Fn(&str) -> Option<Vec<u8>>) -> String {
    let mut body = String::new();
    for it in items(blocks) {
        let mut style = String::new();
        if it.depth > 0 {
            style.push_str(&format!("margin-left:{}em;", f32::from(it.depth) * 1.5));
        }
        let (text_hex, bg_hex) = css_colors(&it.color);
        if let Some(hex) = bg_hex {
            style.push_str(&format!("background:{hex};padding:2px 6px;border-radius:4px;"));
        }
        if let Some(hex) = text_hex {
            style.push_str(&format!("color:{hex};"));
        }
        let attr = if style.is_empty() { String::new() } else { format!(" style=\"{style}\"") };
        let prefix = match &it.marker {
            Marker::None => String::new(),
            Marker::Bullet => "<span class=\"m\">•</span> ".into(),
            Marker::Num(n) => format!("<span class=\"m\">{n}.</span> "),
            Marker::Todo(c) => format!("<span class=\"m\">{}</span> ", if *c { "☑" } else { "☐" }),
            Marker::Toggle => "<span class=\"m\">▸</span> ".into(),
        };
        let text = html_runs(&it.runs);
        match &it.kind {
            Kind::Para => {
                if text.is_empty() && it.marker == Marker::None {
                    body.push_str("<p class=\"empty\">&nbsp;</p>\n");
                } else {
                    body.push_str(&format!("<p{attr}>{prefix}{text}</p>\n"));
                }
            }
            Kind::Heading(l) => body.push_str(&format!("<h{}{attr}>{text}</h{}>\n", l + 1, l + 1)),
            Kind::Quote => body.push_str(&format!("<blockquote{attr}>{text}</blockquote>\n")),
            Kind::Callout(icon) => body.push_str(&format!(
                "<div class=\"callout\"{attr}><span class=\"icon\">{}</span><div>{text}</div></div>\n",
                escape(icon)
            )),
            Kind::Code(lang) => {
                let code: String = it.runs.iter().map(|r| r.text.as_str()).collect();
                body.push_str(&format!("<pre><code class=\"lang-{}\">{}</code></pre>\n", escape(lang), escape(&code)));
            }
            Kind::Divider => body.push_str("<hr>\n"),
            Kind::Table(rows) => {
                body.push_str(&format!("<table{attr} style=\"border-collapse:collapse;margin:.6em 0\">\n"));
                for (ri, row) in rows.iter().enumerate() {
                    body.push_str("<tr>");
                    for c in row {
                        if c.hidden() {
                            continue;
                        }
                        let cell = html_runs(&c.runs);
                        let bg = c
                            .fill
                            .as_deref()
                            .and_then(|f| css_color(&format!("bg-{f}")))
                            .map(|(hex, _)| hex)
                            .or(if ri == 0 { Some("#f4f3f3") } else { None });
                        let weight = if ri == 0 { "font-weight:600;" } else { "" };
                        let bg = bg.map(|h| format!("background:{h};")).unwrap_or_default();
                        let colspan = if c.span > 1 { format!(" colspan=\"{}\"", c.span) } else { String::new() };
                        let rowspan = if c.down > 0 { format!(" rowspan=\"{}\"", c.down + 1) } else { String::new() };
                        body.push_str(&format!(
                            "<td{colspan}{rowspan} style=\"border:1px solid #ddd;padding:4px 8px;vertical-align:top;{weight}{bg}\">{cell}</td>"
                        ));
                    }
                    body.push_str("</tr>\n");
                }
                body.push_str("</table>\n");
            }
            Kind::Image(path) => {
                let caption = it.runs.iter().map(|r| r.text.as_str()).collect::<String>();
                let src = if path.starts_with("http://") || path.starts_with("https://") {
                    Some(path.clone())
                } else {
                    read_asset(path).map(|b| format!("data:{};base64,{}", mime_of(path), base64(&b)))
                };
                match src {
                    Some(src) => body.push_str(&format!(
                        "<figure><img src=\"{}\" alt=\"{}\"><figcaption>{}</figcaption></figure>\n",
                        escape(&src),
                        escape(&caption),
                        escape(&caption)
                    )),
                    None => body.push_str(&format!("<p class=\"missing\">[{}]</p>\n", escape(&caption))),
                }
            }
            Kind::File => body.push_str(&format!("<p{attr}>📎 {text}</p>\n")),
        }
    }
    body
}

/// The blocks as readable plain text, without any formatting marker; links keep their address.
pub fn plain_text(blocks: &[Block]) -> String {
    let joined = |runs: &[Run]| {
        let mut o = String::new();
        let mut i = 0;
        while i < runs.len() {
            let link = runs[i].style.link.clone();
            let start = o.len();
            while i < runs.len() && runs[i].style.link == link {
                o.push_str(&runs[i].text);
                i += 1;
            }
            if let Some(url) = link
                && o[start..] != url
            {
                o.push_str(&format!(" ({url})"));
            }
        }
        o
    };
    let mut out = String::new();
    for it in items(blocks) {
        out.push_str(&"  ".repeat(usize::from(it.depth)));
        match &it.marker {
            Marker::None => {}
            Marker::Bullet | Marker::Toggle => out.push_str("- "),
            Marker::Num(n) => out.push_str(&format!("{n}. ")),
            Marker::Todo(c) => out.push_str(if *c { "[x] " } else { "[ ] " }),
        }
        match &it.kind {
            Kind::Table(rows) => {
                let lines: Vec<String> = rows
                    .iter()
                    .map(|r| r.iter().filter(|c| !c.hidden()).map(|c| joined(&c.runs)).collect::<Vec<_>>().join(" | "))
                    .collect();
                out.push_str(&lines.join("\n"));
            }
            Kind::Divider => out.push_str("---"),
            _ => out.push_str(&joined(&it.runs)),
        }
        out.push('\n');
    }
    out
}

/// The page as a formatted HTML document for an email body.
pub fn email_html(blocks: &[Block], read_asset: &dyn Fn(&str) -> Option<Vec<u8>>) -> String {
    format!(
        "<html><head><meta charset=\"utf-8\"><style>body{{font-family:-apple-system,Helvetica,Arial,sans-serif;font-size:14px;line-height:1.5;color:#222}}p{{margin:0 0 .6em}}h2,h3,h4{{margin:1em 0 .4em}}blockquote{{margin:.6em 0;padding-left:.8em;border-left:3px solid #ccc;color:#555}}pre{{background:#f4f3f3;padding:8px;border-radius:4px}}.m{{color:#888}}.callout{{background:#f0efed;padding:8px 10px;border-radius:6px;margin:.6em 0}}img{{max-width:100%}}</style></head><body>{}</body></html>",
        html_body(blocks, read_asset)
    )
}

/// An unsent email (`.eml`) holding the page: formatted HTML and a Markdown text version. Opened with the
/// system's mail application (Mail, Outlook...), it shows as a draft ready to address and send.
pub fn to_eml(title: &str, blocks: &[Block], read_asset: &dyn Fn(&str) -> Option<Vec<u8>>) -> String {
    let wrap = |s: &str| -> String {
        let b = base64(s.as_bytes());
        b.as_bytes().chunks(76).map(|c| String::from_utf8_lossy(c).into_owned()).collect::<Vec<_>>().join("\r\n")
    };
    let subject: String = title.chars().filter(|c| !c.is_control()).collect();
    let html = email_html(blocks, read_asset);
    let text = crate::blocks::to_markdown(blocks);
    let boundary = "=_notecraft_alt_boundary";
    format!(
        "X-Unsent: 1\r\nMIME-Version: 1.0\r\nSubject: =?UTF-8?B?{}?=\r\nContent-Type: multipart/alternative; boundary=\"{boundary}\"\r\n\r\n--{boundary}\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Transfer-Encoding: base64\r\n\r\n{}\r\n--{boundary}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Transfer-Encoding: base64\r\n\r\n{}\r\n--{boundary}--\r\n",
        base64(subject.as_bytes()),
        wrap(&text),
        wrap(&html),
    )
}

/// A standalone HTML page (images are embedded).
pub fn to_html(title: &str, blocks: &[Block], read_asset: &dyn Fn(&str) -> Option<Vec<u8>>) -> String {
    let body = html_body(blocks, read_asset);
    format!(
        "<!doctype html>\n<html lang=\"en\"><head><meta charset=\"utf-8\"><title>{t}</title>\n<style>\n\
body{{font-family:-apple-system,BlinkMacSystemFont,'Segoe UI',Helvetica,Arial,sans-serif;max-width:46rem;margin:3rem auto;padding:0 1rem;line-height:1.6;color:#37352f}}\n\
h1{{font-size:2.2rem;margin-bottom:1.5rem}}h2{{margin-top:1.8rem}}h3{{margin-top:1.4rem}}h4{{margin-top:1.2rem}}\n\
p{{margin:.3rem 0}}.m{{display:inline-block;min-width:1.2em}}.empty{{height:1rem}}\n\
code{{background:#f1f1ef;border-radius:3px;padding:0 .3em;font-family:ui-monospace,Menlo,monospace;font-size:.9em}}\n\
pre{{background:#f7f6f3;padding:1rem;border-radius:6px;overflow:auto}}pre code{{background:none;padding:0}}\n\
blockquote{{border-left:3px solid #37352f;margin:.6rem 0;padding-left:1rem}}\n\
.callout{{display:flex;gap:.6rem;background:#f1f1ef;padding:1rem;border-radius:6px;margin:.6rem 0}}\n\
.mention{{background:#f1f1ef;border-radius:3px;padding:0 .3em}}img{{max-width:100%}}figure{{margin:1rem 0}}figcaption{{color:#787774;font-size:.9rem}}\n\
a{{color:#337ea9}}hr{{border:none;border-top:1px solid #e9e9e7;margin:1.2rem 0}}\n\
</style></head><body>\n<h1>{t}</h1>\n{body}</body></html>\n",
        t = escape(title),
    )
}

// ---------------------------------------------------------------------------
// ZIP (stored) and DOCX

fn crc32(data: &[u8]) -> u32 {
    let mut table = [0u32; 256];
    for (i, slot) in table.iter_mut().enumerate() {
        let mut c = i as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
        }
        *slot = c;
    }
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc = table[((crc ^ u32::from(b)) & 0xFF) as usize] ^ (crc >> 8);
    }
    !crc
}

fn zip_stored(files: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, data) in files {
        let offset = out.len() as u32;
        let crc = crc32(data);
        let size = data.len() as u32;
        let nlen = name.len() as u16;
        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0x21, 0x00]);
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&nlen.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(data);
        central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0x21, 0x00]);
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&nlen.to_le_bytes());
        central.extend_from_slice(&[0; 12]);
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name.as_bytes());
    }
    let cd_offset = out.len() as u32;
    out.extend_from_slice(&central);
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&(files.len() as u16).to_le_bytes());
    out.extend_from_slice(&(files.len() as u16).to_le_bytes());
    out.extend_from_slice(&(central.len() as u32).to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

fn docx_run(text: &str, st: &Style, rel: Option<&str>, size: Option<u32>, bold: bool) -> String {
    let mut props = String::new();
    if bold || st.bold {
        props.push_str("<w:b/>");
    }
    if st.italic {
        props.push_str("<w:i/>");
    }
    if st.strike {
        props.push_str("<w:strike/>");
    }
    if st.code {
        props.push_str("<w:rFonts w:ascii=\"Courier New\" w:hAnsi=\"Courier New\"/>");
    }
    if rel.is_some() {
        props.push_str("<w:color w:val=\"337EA9\"/><w:u w:val=\"single\"/>");
    } else if st.underline {
        props.push_str("<w:u w:val=\"single\"/>");
    }
    if let Some(s) = size {
        props.push_str(&format!("<w:sz w:val=\"{}\"/>", s * 2));
    }
    if let Some(hex) = st.mark.as_deref().and_then(|m| crate::inline::highlight_hex(m, false)) {
        props.push_str(&format!("<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"{}\"/>", &hex[1..]));
    }
    let mut body = String::new();
    for (k, part) in text.split('\n').enumerate() {
        if k > 0 {
            body.push_str("<w:br/>");
        }
        body.push_str(&format!("<w:t xml:space=\"preserve\">{}</w:t>", escape(part)));
    }
    let run = format!("<w:r><w:rPr>{props}</w:rPr>{body}</w:r>");
    match rel {
        Some(r) => format!("<w:hyperlink r:id=\"{r}\">{run}</w:hyperlink>"),
        None => run,
    }
}

/// The runs of a paragraph; every link address gets one relationship id.
fn docx_runs(runs: &[Run], links: &mut Vec<String>, size: Option<u32>, bold: bool) -> String {
    let mut o = String::new();
    for r in runs {
        let rel = r.style.link.as_ref().map(|u| {
            let k = links.iter().position(|x| x == u).unwrap_or_else(|| {
                links.push(u.clone());
                links.len() - 1
            });
            format!("rIdL{k}")
        });
        o.push_str(&docx_run(&r.text, &r.style, rel.as_deref(), size, bold));
    }
    o
}

/// A table across the page: thin borders, a shaded header row repeated on each page, cell fills.
fn docx_table(rows: &[Vec<Cell>], indent: u32, links: &mut Vec<String>) -> String {
    let weights = column_weights(rows);
    let total: f32 = weights.iter().sum();
    if total <= 0.0 {
        return String::new();
    }
    // A4 minus the margins, in twentieths of a point
    let width = 9638_u32.saturating_sub(indent);
    let widths: Vec<u32> = weights.iter().map(|w| (width as f32 * w / total) as u32).collect();
    let borders: String = ["top", "left", "bottom", "right", "insideH", "insideV"]
        .iter()
        .map(|side| format!("<w:{side} w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"DDDDDD\"/>"))
        .collect();
    let mut o = format!(
        "<w:tbl><w:tblPr><w:tblW w:w=\"{width}\" w:type=\"dxa\"/><w:tblInd w:w=\"{indent}\" w:type=\"dxa\"/><w:tblBorders>{borders}</w:tblBorders><w:tblCellMar><w:left w:w=\"100\" w:type=\"dxa\"/><w:right w:w=\"100\" w:type=\"dxa\"/></w:tblCellMar></w:tblPr><w:tblGrid>"
    );
    for w in &widths {
        o.push_str(&format!("<w:gridCol w:w=\"{w}\"/>"));
    }
    o.push_str("</w:tblGrid>");
    for (ri, row) in rows.iter().enumerate() {
        o.push_str("<w:tr>");
        if ri == 0 {
            o.push_str("<w:trPr><w:tblHeader/></w:trPr>");
        }
        for (ci, w) in widths.iter().enumerate() {
            let cell = row.get(ci);
            // a cell covered from the left is part of the wider cell before it
            if cell.is_some_and(|c| c.span == 0) {
                continue;
            }
            let span = cell.map_or(1, |c| c.span.max(1));
            let cell_w: u32 = widths.iter().skip(ci).take(span).sum::<u32>().max(*w);
            let fill = cell
                .and_then(|c| c.fill.as_deref())
                .and_then(|f| css_color(&format!("bg-{f}")))
                .map(|(hex, _)| hex.trim_start_matches('#').to_ascii_uppercase())
                .or_else(|| (ri == 0).then(|| "F4F3F3".to_string()));
            let shade = fill.map(|f| format!("<w:shd w:val=\"clear\" w:fill=\"{f}\"/>")).unwrap_or_default();
            let runs = cell.map(|c| docx_runs(&c.runs, links, None, ri == 0)).unwrap_or_default();
            let grid_span = if span > 1 { format!("<w:gridSpan w:val=\"{span}\"/>") } else { String::new() };
            let v_merge = match cell {
                Some(c) if c.under => "<w:vMerge/>",
                Some(c) if c.down > 0 => "<w:vMerge w:val=\"restart\"/>",
                _ => "",
            };
            o.push_str(&format!(
                "<w:tc><w:tcPr><w:tcW w:w=\"{cell_w}\" w:type=\"dxa\"/>{grid_span}{v_merge}{shade}</w:tcPr><w:p><w:pPr><w:pStyle w:val=\"TableText\"/></w:pPr>{runs}</w:p></w:tc>"
            ));
        }
        o.push_str("</w:tr>");
    }
    // Word wants a paragraph after a table
    o.push_str("</w:tbl><w:p><w:pPr><w:spacing w:after=\"0\"/></w:pPr></w:p>");
    o
}

/// A Word document (opens in Word, Pages, LibreOffice), with real heading styles and lists.
pub fn to_docx(title: &str, blocks: &[Block], read_asset: &dyn Fn(&str) -> Option<Vec<u8>>) -> Vec<u8> {
    let mut links: Vec<String> = Vec::new();
    let mut media: Vec<(String, Vec<u8>)> = Vec::new();
    let mut body = String::new();
    // one numbering instance per numbered list, so that each starts again at 1
    let mut numbered_lists: Vec<u8> = Vec::new();
    let mut open_lists: Vec<usize> = Vec::new();
    let para = |ppr: &str, runs: &str| format!("<w:p><w:pPr>{ppr}</w:pPr>{runs}</w:p>");
    let styled = |style: &str| format!("<w:pStyle w:val=\"{style}\"/>");
    body.push_str(&para(&styled("Title"), &docx_run(title, &Style::default(), None, None, false)));
    for it in items(blocks) {
        if let Kind::Table(rows) = &it.kind {
            body.push_str(&docx_table(rows, u32::from(it.depth) * 360, &mut links));
            continue;
        }
        let indent = u32::from(it.depth) * 360;
        let mut runs = String::new();
        let mut caption_after: Option<String> = None;
        let level = it.depth.min(8);
        let list = match &it.marker {
            Marker::Bullet => Some(1),
            Marker::Num(n) => {
                let depth = usize::from(level);
                if *n == 1 || open_lists.get(depth).is_none_or(|id| *id == 0) {
                    numbered_lists.push(level);
                    open_lists.resize(depth + 1, 0);
                    open_lists[depth] = numbered_lists.len() + 1;
                }
                open_lists.get(depth).copied()
            }
            _ => None,
        };
        match &it.marker {
            Marker::Todo(c) => {
                runs.push_str(&docx_run(if *c { "☑  " } else { "☐  " }, &Style::default(), None, None, false))
            }
            Marker::Toggle => runs.push_str(&docx_run("▸  ", &Style::default(), None, None, false)),
            _ => {}
        }
        match &it.kind {
            Kind::Divider => {
                body.push_str(&para(
                    "<w:pBdr><w:bottom w:val=\"single\" w:sz=\"6\" w:space=\"1\" w:color=\"BBBBBB\"/></w:pBdr>",
                    "",
                ));
                continue;
            }
            Kind::Image(p) => {
                let cap: String = it.runs.iter().map(|r| r.text.as_str()).collect();
                let bytes = read_asset(p);
                let ext = bytes.as_deref().and_then(|b| {
                    if b.starts_with(b"\x89PNG") {
                        Some("png")
                    } else if b.starts_with(&[0xFF, 0xD8]) {
                        Some("jpeg")
                    } else if b.starts_with(b"GIF8") {
                        Some("gif")
                    } else {
                        None
                    }
                });
                match (bytes, ext) {
                    (Some(b), Some(ext)) => {
                        let (pw, ph) = image_size(&b).unwrap_or((600, 400));
                        let (mut cx, mut cy) = (u64::from(pw.max(1)) * 9525, u64::from(ph.max(1)) * 9525);
                        let scale = (6_000_000.0 / cx as f64).min(8_000_000.0 / cy as f64).min(1.0);
                        cx = (cx as f64 * scale) as u64;
                        cy = (cy as f64 * scale) as u64;
                        let k = media.len();
                        media.push((format!("image{}.{ext}", k + 1), b));
                        runs.push_str(&format!(
                            "<w:r><w:drawing><wp:inline distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\"><wp:extent cx=\"{cx}\" cy=\"{cy}\"/><wp:docPr id=\"{id}\" name=\"Image {id}\" descr=\"{alt}\"/><a:graphic xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"><pic:pic xmlns:pic=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"><pic:nvPicPr><pic:cNvPr id=\"{id}\" name=\"image{id}.{ext}\"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed=\"rIdI{k}\"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r>",
                            id = k + 1,
                            alt = escape(&cap)
                        ));
                        if !cap.is_empty() {
                            caption_after = Some(cap);
                        }
                    }
                    _ => runs.push_str(&docx_run(
                        &format!("[{}]", if cap.is_empty() { "image" } else { &cap }),
                        &Style::default(),
                        None,
                        None,
                        false,
                    )),
                }
            }
            Kind::File => runs.push_str(&docx_run("📎 ", &Style::default(), None, None, false)),
            Kind::Callout(icon) => runs.push_str(&docx_run(&format!("{icon}  "), &Style::default(), None, None, false)),
            _ => {}
        }
        if !matches!(it.kind, Kind::Image(_)) {
            runs.push_str(&docx_runs(&it.runs, &mut links, None, false));
        }
        let style = match &it.kind {
            Kind::Heading(1) => Some("Heading1"),
            Kind::Heading(2) => Some("Heading2"),
            Kind::Heading(_) => Some("Heading3"),
            Kind::Quote => Some("Quote"),
            Kind::Callout(_) => Some("Callout"),
            Kind::Code(_) => Some("Code"),
            _ if list.is_some() => Some("ListParagraph"),
            _ => None,
        };
        let mut ppr = style.map(styled).unwrap_or_default();
        if let Some(id) = list {
            ppr.push_str(&format!("<w:numPr><w:ilvl w:val=\"{level}\"/><w:numId w:val=\"{id}\"/></w:numPr>"));
        } else if indent > 0 {
            ppr.push_str(&format!("<w:ind w:left=\"{indent}\"/>"));
        }
        if matches!(it.kind, Kind::Image(_)) {
            ppr.push_str("<w:jc w:val=\"center\"/>");
        }
        body.push_str(&para(&ppr, &runs));
        if let Some(cap) = caption_after {
            body.push_str(&para(&styled("Caption"), &docx_run(&cap, &Style::default(), None, None, false)));
        }
    }
    let mut rels = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">",
    );
    for (k, u) in links.iter().enumerate() {
        rels.push_str(&format!(
            "<Relationship Id=\"rIdL{k}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink\" Target=\"{}\" TargetMode=\"External\"/>",
            escape(u)
        ));
    }
    for (k, (name, _)) in media.iter().enumerate() {
        rels.push_str(&format!(
            "<Relationship Id=\"rIdI{k}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/image\" Target=\"media/{name}\"/>"
        ));
    }
    for (id, kind, target) in [
        ("rIdStyles", "styles", "styles.xml"),
        ("rIdNum", "numbering", "numbering.xml"),
        ("rIdFoot", "footer", "footer1.xml"),
    ] {
        rels.push_str(&format!(
            "<Relationship Id=\"{id}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/{kind}\" Target=\"{target}\"/>"
        ));
    }
    rels.push_str("</Relationships>");
    let document = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\"><w:body>{body}<w:sectPr><w:footerReference w:type=\"default\" r:id=\"rIdFoot\"/><w:pgSz w:w=\"11906\" w:h=\"16838\"/><w:pgMar w:top=\"1134\" w:right=\"1134\" w:bottom=\"1134\" w:left=\"1134\" w:header=\"708\" w:footer=\"708\" w:gutter=\"0\"/></w:sectPr></w:body></w:document>"
    );
    let content_types = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Default Extension=\"png\" ContentType=\"image/png\"/><Default Extension=\"jpeg\" ContentType=\"image/jpeg\"/><Default Extension=\"gif\" ContentType=\"image/gif\"/><Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/><Override PartName=\"/word/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml\"/><Override PartName=\"/word/numbering.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml\"/><Override PartName=\"/word/footer1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.footer+xml\"/></Types>";
    let root_rels = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"word/document.xml\"/></Relationships>";
    let mut files: Vec<(String, Vec<u8>)> = vec![
        ("[Content_Types].xml".into(), content_types.as_bytes().to_vec()),
        ("_rels/.rels".into(), root_rels.as_bytes().to_vec()),
        ("word/document.xml".into(), document.into_bytes()),
        ("word/_rels/document.xml.rels".into(), rels.into_bytes()),
        ("word/styles.xml".into(), crate::docx_parts::styles().into_bytes()),
        ("word/numbering.xml".into(), crate::docx_parts::numbering(&numbered_lists).into_bytes()),
        ("word/footer1.xml".into(), crate::docx_parts::footer().into_bytes()),
    ];
    for (name, bytes) in media {
        files.push((format!("word/media/{name}"), bytes));
    }
    let refs: Vec<(&str, Vec<u8>)> = files.iter().map(|(n, b)| (n.as_str(), b.clone())).collect();
    zip_stored(&refs)
}

// ---------------------------------------------------------------------------
// shared helpers for images

/// Pixel size of a PNG, JPEG or GIF (read from the file header).
pub(crate) fn image_size(b: &[u8]) -> Option<(u32, u32)> {
    if b.len() > 24 && b.starts_with(b"\x89PNG") {
        let w = u32::from_be_bytes(b[16..20].try_into().ok()?);
        let h = u32::from_be_bytes(b[20..24].try_into().ok()?);
        return Some((w, h));
    }
    if b.len() > 10 && (b.starts_with(b"GIF87a") || b.starts_with(b"GIF89a")) {
        return Some((u32::from(u16::from_le_bytes([b[6], b[7]])), u32::from(u16::from_le_bytes([b[8], b[9]]))));
    }
    if b.starts_with(&[0xFF, 0xD8]) {
        let mut i = 2;
        while i + 9 < b.len() {
            if b[i] != 0xFF {
                i += 1;
                continue;
            }
            let m = b[i + 1];
            if m == 0xFF {
                i += 1;
                continue;
            }
            if (0xC0..=0xCF).contains(&m) && !matches!(m, 0xC4 | 0xC8 | 0xCC) {
                let h = u32::from(u16::from_be_bytes([b[i + 5], b[i + 6]]));
                let w = u32::from(u16::from_be_bytes([b[i + 7], b[i + 8]]));
                return Some((w, h));
            }
            if matches!(m, 0xD8 | 0x01) || (0xD0..=0xD7).contains(&m) {
                i += 2;
                continue;
            }
            let len = usize::from(u16::from_be_bytes([b[i + 2], b[i + 3]]));
            i += 2 + len;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blocks::from_markdown;

    fn sample() -> Vec<Block> {
        from_markdown(
            "# Title\n\nSome **bold** and [a link](https://example.com) with é and €.\n\n1. one\n2. two\n\n- [x] done\n\n```rust\nfn main() {}\n```\n\n---\n\n> quoted\n",
        )
    }

    #[test]
    fn html_has_structure_and_escapes() {
        let html = to_html("A & B", &sample(), &|_| None);
        assert!(html.contains("<title>A &amp; B</title>"));
        assert!(html.contains("<h2>Title</h2>"));
        assert!(html.contains("<strong>bold</strong>"));
        assert!(html.contains("<a href=\"https://example.com\">a link</a>"));
        assert!(html.contains("<span class=\"m\">2.</span>"));
        assert!(html.contains("<blockquote>quoted</blockquote>"));
        assert!(html.contains("fn main() {}"));
    }

    #[test]
    fn table_of_contents_lists_headings() {
        let blocks = from_markdown("<!--toc-->\n\n# One\n\n## Two\n");
        let html = to_html("T", &blocks, &|_| None);
        assert!(html.contains("<p>One</p>"));
        assert!(html.contains("margin-left:1.5em;\">Two</p>"));
    }

    #[test]
    fn base64_matches_known_values() {
        assert_eq!(base64(b"Man"), "TWFu");
        assert_eq!(base64(b"Ma"), "TWE=");
        assert_eq!(base64(b"M"), "TQ==");
    }

    #[test]
    fn tables_are_real_tables_without_markers() {
        let blocks = vec![Block::new(
            BlockKind::Table,
            "| **Bold** | [docs](https://example.com) |\n|---|---|\n| a | <!--bg:green-->b |",
        )];
        let plain = plain_text(&blocks);
        assert_eq!(plain, "Bold | docs (https://example.com)\na | b\n");

        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(to_docx("T", &blocks, &|_| None))).unwrap();
        let mut xml = String::new();
        for i in 0..zip.len() {
            let mut entry = zip.by_index(i).unwrap();
            if entry.name().is_ok_and(|n| n == "word/document.xml") {
                std::io::Read::read_to_string(&mut entry, &mut xml).unwrap();
            }
        }
        assert_eq!(xml.matches("<w:tr>").count(), 2);
        assert_eq!(xml.matches("<w:tc>").count(), 4);
        assert!(xml.contains("w:fill=\"EDF3EC\"") && xml.contains("<w:hyperlink r:id=\"rIdL0\">"));
        assert!(!xml.contains("**"));

        let long = format!("| h |\n|---|\n{}", "| row |\n".repeat(120));
        assert!(crate::pdf::to_pdf("T", &[Block::new(BlockKind::Table, &long)], &|_| None).starts_with(b"%PDF"));
    }

    fn merged_table() -> Vec<Block> {
        // "Total" covers two columns; "Team" covers two rows
        vec![Block::new(
            BlockKind::Table,
            "| Name | Q1 | Q2 |\n|---|---|---|\n| Team | <!--span:2-->Total | <!--span:0--> |\n| <!--up-->x | 1 | 2 |",
        )]
    }

    fn docx_xml(blocks: &[Block]) -> String {
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(to_docx("T", blocks, &|_| None))).unwrap();
        let mut xml = String::new();
        for i in 0..zip.len() {
            let mut entry = zip.by_index(i).unwrap();
            if entry.name().is_ok_and(|n| n == "word/document.xml") {
                std::io::Read::read_to_string(&mut entry, &mut xml).unwrap();
            }
        }
        xml
    }

    #[test]
    fn merged_cells_keep_their_shape_in_word() {
        let xml = docx_xml(&merged_table());
        assert!(xml.contains("<w:gridSpan w:val=\"2\"/>"), "a sideways merge is a grid span: {xml}");
        assert!(xml.contains("<w:vMerge w:val=\"restart\"/>"), "a downward merge starts on its first cell");
        assert!(xml.contains("<w:vMerge/>"), "and continues on the cells below it");
        // row 2 holds Team and a merged Total (the covered cell is not written); row 3 holds its 3 cells
        assert_eq!(xml.matches("<w:tr>").count(), 3);
        assert_eq!(xml.matches("<w:tc>").count(), 3 + 2 + 3, "{xml}");
        assert!(xml.contains("Total") && !xml.contains("span:") && !xml.contains("<!--up"));
    }

    #[test]
    fn merged_cells_keep_their_shape_in_html_and_text() {
        let html = email_html(&merged_table(), &|_| None);
        assert!(html.contains("colspan=\"2\""), "{html}");
        assert!(html.contains("rowspan=\"2\""), "{html}");
        assert!(!html.contains("span:") && !html.contains("<!--up"), "{html}");
        // 3 + 2 cells are drawn in the first two rows, then the 3 cells of the last row
        assert_eq!(html.matches("<td").count(), 3 + 2 + 3 - 1, "{html}");
        let text = plain_text(&merged_table());
        assert_eq!(text, "Name | Q1 | Q2\nTeam | Total\n1 | 2\n");
    }

    #[test]
    fn a_table_with_merged_cells_makes_a_pdf() {
        let pdf = crate::pdf::to_pdf("T", &merged_table(), &|_| None);
        assert!(pdf.starts_with(b"%PDF"));
    }

    #[test]
    fn word_uses_real_styles_and_lists_that_restart() {
        let blocks = from_markdown("## Part\n\n- a\n\n1. one\n2. two\n\ntext\n\n1. again\n");
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(to_docx("T", &blocks, &|_| None))).unwrap();
        let mut read = |name: &str| {
            for i in 0..zip.len() {
                let mut entry = zip.by_index(i).unwrap();
                if entry.name().is_ok_and(|n| n == name) {
                    let mut out = String::new();
                    std::io::Read::read_to_string(&mut entry, &mut out).unwrap();
                    return out;
                }
            }
            panic!("no {name}");
        };
        let doc = read("word/document.xml");
        assert!(doc.contains("w:val=\"Title\"") && doc.contains("w:val=\"Heading2\""));
        for id in 1..=3 {
            assert!(doc.contains(&format!("<w:numId w:val=\"{id}\"/>")), "list {id}");
        }
        assert!(!doc.contains("<w:numId w:val=\"4\"/>"));
        assert!(read("word/styles.xml").contains("Calibri"));
        assert_eq!(read("word/numbering.xml").matches("<w:startOverride").count(), 2);
    }

    #[test]
    fn crc_matches_known_value() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn docx_is_a_zip_with_the_document() {
        let bytes = to_docx("T", &sample(), &|_| None);
        // read it with a real zip reader, entry by entry: a wrong central directory is a file Word refuses
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("a readable archive");
        let mut document = String::new();
        for i in 0..zip.len() {
            let mut entry = zip.by_index(i).expect("a readable entry");
            let mut data = Vec::new();
            std::io::Read::read_to_end(&mut entry, &mut data).expect("its content matches its checksum");
            if entry.name().is_ok_and(|n| n == "word/document.xml") {
                document = String::from_utf8(data).unwrap();
            }
        }
        assert!(document.contains("<w:b/>") && document.contains("bold"));
    }

    const PIXEL_PNG: &str =
        "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";

    fn pixel() -> Vec<u8> {
        crate::vault::decode(PIXEL_PNG).unwrap()
    }

    #[test]
    fn pdf_is_well_formed_and_paginates() {
        let long: String = "word ".repeat(2000);
        let mut blocks = sample();
        blocks.push(Block::paragraph(&long));
        let short = crate::pdf::to_pdf("Title é", &sample(), &|_| None);
        let bytes = crate::pdf::to_pdf("Title é", &blocks, &|_| None);
        assert!(bytes.starts_with(b"%PDF-"));
        assert!(String::from_utf8_lossy(&bytes[bytes.len().saturating_sub(16)..]).contains("%%EOF"));
        assert!(bytes.len() > short.len(), "long text spans more pages");
    }

    #[test]
    fn images_are_embedded_in_pdf_and_word() {
        let blocks = from_markdown("![A red pixel](assets/p.png)\n");
        let read = |p: &str| (p == "assets/p.png").then(pixel);
        let docx = to_docx("T", &blocks, &read);
        assert!(String::from_utf8_lossy(&docx).contains("word/media/image1.png"));
        let with = crate::pdf::to_pdf("T", &blocks, &read);
        let without = crate::pdf::to_pdf("T", &blocks, &|_| None);
        assert!(String::from_utf8_lossy(&with).contains("/Subtype/Image"));
        assert!(!String::from_utf8_lossy(&without).contains("/Subtype/Image"));
        assert_eq!(image_size(&pixel()), Some((1, 1)));
    }
}

#[cfg(test)]
mod eml_tests {
    use super::*;
    use crate::blocks::{Block, BlockKind};

    #[test]
    fn a_table_is_sent_as_a_real_table_with_its_cell_fills() {
        let blocks = vec![Block::new(BlockKind::Table, "| Item | Price |\n|---|---|\n| Pen | <!--bg:green-->**2** |")];
        let html = email_html(&blocks, &|_| None);
        assert!(html.contains("<table") && html.contains("<td") && html.contains("</table>"), "{html}");
        assert!(html.contains("<strong>2</strong>") || html.contains("<b>2</b>"), "{html}");
        assert!(html.contains("#edf3ec"), "the cell fill is kept: {html}");
        assert!(!html.contains("bg:green"), "{html}");
    }

    #[test]
    fn the_email_draft_carries_formatted_html_and_text() {
        let blocks = vec![Block::new(BlockKind::Heading(1), "Plan"), Block::new(BlockKind::Paragraph, "a **b** c")];
        let eml = to_eml("Plan é", &blocks, &|_| None);
        assert!(eml.starts_with("X-Unsent: 1\r\n"));
        assert!(eml.contains("multipart/alternative"));
        assert!(eml.contains("text/html; charset=utf-8"));
        assert!(eml.contains("Subject: =?UTF-8?B?"));
        assert!(eml.ends_with("--\r\n"));
    }
}
