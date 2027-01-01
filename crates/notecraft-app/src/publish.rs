//! Publishing pages on the web: what is sent, how it is prepared and where the record is kept.
//!
//! The record of what is published lives in the app data folder, never inside the notes, so a
//! shared or exported workspace carries no trace of it and no secret address.

use notecraft_ai::publish::{worker_version, Cloudflare, PubError, Setup};
use notecraft_core::publications::backup_path;
use notecraft_core::publish_html::{render_page, Cover, Hooks, NavLink, Options};
use notecraft_core::{DocId, Workspace};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

const MAX_PAGES: usize = 200;
const MAX_IMAGE_WIDTH: u32 = 1600;
/// The largest value Cloudflare KV takes.
const MAX_HTML_BYTES: u64 = 25 * 1024 * 1024;
/// Replaced by the real address when the page is sent (link previews need an absolute address).
const HOST_MARK: &str = "https://__NC_HOST__";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SetupRec {
    pub account: String,
    pub namespace: String,
    pub host: String,
    /// The Worker deployed by that setup; empty in older records.
    #[serde(default)]
    pub worker: String,
}

impl SetupRec {
    /// Whether the deployed Worker is the one of this build.
    fn is_current(&self) -> bool {
        self.worker == worker_version()
    }

    fn to_setup(&self) -> Setup {
        Setup { account: self.account.clone(), namespace: self.namespace.clone(), host: self.host.clone() }
    }
    fn from_setup(s: &Setup) -> Self {
        SetupRec {
            account: s.account.clone(),
            namespace: s.namespace.clone(),
            host: s.host.clone(),
            worker: worker_version(),
        }
    }
}

/// One published page or section.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Entry {
    pub secret: String,
    pub with_children: bool,
    pub url: String,
    /// A name given in the sidebar, for files only; empty means the file name.
    #[serde(default)]
    pub name: String,
    /// (page id, `updated` stamp of the page when it was sent)
    pub pages: Vec<(String, String)>,
    pub at: String,
    /// Every file sent under the secret: what has to be removed, even before Cloudflare lists it.
    #[serde(default)]
    pub keys: Vec<String>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Store {
    #[serde(default)]
    pub setup: Option<SetupRec>,
    /// workspace folder -> root page id -> entry
    #[serde(default)]
    pub sites: BTreeMap<String, BTreeMap<String, Entry>>,
    /// HTML files published as they are: file path -> entry (`pages` holds the path and the stamp
    /// of the file when it was sent). Not tied to a workspace.
    #[serde(default)]
    pub files: BTreeMap<String, Entry>,
    /// What went wrong while reading the record, to be told once.
    #[serde(skip)]
    pub problem: Option<Problem>,
    /// The record could not be read nor set aside: never write over it.
    #[serde(skip)]
    locked: bool,
    /// The workspace already looked at by `adopt`.
    #[serde(skip)]
    adopted_for: String,
}

/// Trouble with the record of publications.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Problem {
    /// The previous record was used instead.
    Recovered,
    /// The record was damaged and no previous one exists; it was set aside.
    Damaged,
    /// The record exists and cannot be read.
    Unreadable,
}

impl Store {
    fn path() -> PathBuf {
        notecraft_core::publications::store_path()
    }

    pub fn load() -> Self {
        Self::load_from(&Self::path())
    }

    fn load_from(path: &Path) -> Self {
        use std::io::ErrorKind;
        let backup = || {
            let s = std::fs::read_to_string(backup_path(path)).ok()?;
            serde_json::from_str::<Store>(&s).ok()
        };
        let recovered = |mut s: Store| {
            s.problem = Some(Problem::Recovered);
            s
        };
        let unreadable = || Store { problem: Some(Problem::Unreadable), locked: true, ..Default::default() };
        match std::fs::read_to_string(path) {
            Ok(text) => match serde_json::from_str(&text) {
                Ok(s) => s,
                Err(_) => {
                    // keep the damaged file: it may still hold addresses
                    let secs = std::time::UNIX_EPOCH.elapsed().map(|d| d.as_secs()).unwrap_or(0);
                    if std::fs::rename(path, path.with_extension(format!("damaged-{secs}.json"))).is_err() {
                        return unreadable();
                    }
                    backup()
                        .map(recovered)
                        .unwrap_or_else(|| Store { problem: Some(Problem::Damaged), ..Default::default() })
                }
            },
            Err(e) if e.kind() == ErrorKind::NotFound => backup().map(recovered).unwrap_or_default(),
            // not text: damaged too, but nothing to parse
            Err(_) => unreadable(),
        }
    }

    pub fn save(&self) -> std::io::Result<()> {
        self.save_to(&Self::path())
    }

    fn save_to(&self, path: &Path) -> std::io::Result<()> {
        if self.locked {
            return Err(std::io::Error::other("the record of publications cannot be read, it is left as it is"));
        }
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let text = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        let good = std::fs::read_to_string(path).ok().filter(|s| serde_json::from_str::<Store>(s).is_ok());
        if good.is_some() {
            std::fs::copy(path, backup_path(path))?;
        }
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, text)?;
        std::fs::rename(&tmp, path)
    }

    pub fn get(&self, ws_root: &str, id: &str) -> Option<&Entry> {
        self.sites.get(ws_root).and_then(|m| m.get(id))
    }

    /// Root pages of the publications of a workspace that are, or contain, one of these pages.
    pub fn roots_with(&self, ws_root: &str, ids: &HashSet<String>) -> Vec<String> {
        let Some(sites) = self.sites.get(ws_root) else { return Vec::new() };
        sites
            .iter()
            .filter(|(root, e)| ids.contains(*root) || e.pages.iter().any(|(p, _)| ids.contains(p)))
            .map(|(root, _)| root.clone())
            .collect()
    }

    /// A workspace folder that was moved or renamed keeps its publications: those recorded under a
    /// folder that is gone, for pages this workspace holds, come to it. Looks once per workspace.
    /// A folder on another disk may only be unplugged: it is left alone. Returns how many moved.
    pub fn adopt(&mut self, ws_root: &str, has_page: impl Fn(&str) -> bool) -> usize {
        if ws_root.is_empty() || self.adopted_for == ws_root {
            return 0;
        }
        self.adopted_for = ws_root.to_string();
        let mut moved = Vec::new();
        for (old, sites) in &mut self.sites {
            if old == ws_root || old.starts_with("/Volumes/") || Path::new(old).exists() {
                continue;
            }
            let ids: Vec<String> = sites.keys().filter(|id| has_page(id)).cloned().collect();
            moved.extend(ids.into_iter().filter_map(|id| sites.remove(&id).map(|e| (id, e))));
        }
        self.sites.retain(|_, sites| !sites.is_empty());
        let n = moved.len();
        for (id, e) in moved {
            self.sites.entry(ws_root.to_string()).or_default().entry(id).or_insert(e);
        }
        n
    }

    pub fn set(&mut self, ws_root: &str, id: &str, e: Entry) {
        self.sites.entry(ws_root.to_string()).or_default().insert(id.to_string(), e);
    }

    pub fn remove(&mut self, ws_root: &str, id: &str) {
        if let Some(m) = self.sites.get_mut(ws_root) {
            m.remove(id);
        }
    }
}

/// True when a page of the publication changed (or went away) since it was sent.
pub fn is_stale(ws: &Workspace, e: &Entry) -> bool {
    e.pages.iter().any(|(id, updated)| ws.pages.get(id).map(|p| &p.meta.updated != updated).unwrap_or(true))
}

/// Size and modification time of a file, to tell whether it changed since it was sent.
pub fn file_stamp(path: &str) -> String {
    let Ok(m) = std::fs::metadata(path) else { return String::new() };
    let time = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
    format!("{}:{}", m.len(), time.map(|d| d.as_nanos()).unwrap_or(0))
}

/// The formats that can be published: what the Worker serves with its right type, and plain text,
/// which is wrapped in a small page.
pub const FILE_TYPES: [&str; 12] =
    ["html", "htm", "pdf", "png", "jpg", "jpeg", "gif", "webp", "svg", "txt", "md", "csv"];

fn text_page(title: &str, text: &str) -> Vec<u8> {
    let esc = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    format!(
        "<!doctype html><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\
<title>{}</title><style>body{{max-width:52rem;margin:2rem auto;padding:0 1rem;font:14px/1.6 ui-monospace,Menlo,monospace}}\
pre{{white-space:pre-wrap;overflow-wrap:anywhere;font:inherit}}</style><pre>{}</pre>",
        esc(title),
        esc(text)
    )
    .into_bytes()
}

/// The address of a publication: a page answers at its folder, another file at its own name.
fn file_url(host: &str, secret: &str, b: &Build) -> String {
    match b.files.last().and_then(|(k, _)| k.split_once('/')) {
        Some((_, name)) if name != "index.html" => format!("{host}/{secret}/{name}"),
        _ => format!("{host}/{secret}/"),
    }
}

/// True when a published file changed (or went away) since it was sent.
pub fn file_changed(path: &str, e: &Entry) -> bool {
    e.pages.first().is_some_and(|(_, stamp)| *stamp != file_stamp(path))
}

/// Why a file cannot be published.
#[derive(Debug, PartialEq)]
pub enum FileError {
    Type,
    TooBig,
    Read(String),
}

/// A publication made of one file. HTML, PDF and images are sent byte for byte, text is wrapped
/// in a small page. Files next to it (images, styles, scripts) are not sent.
pub fn build_file(path: &str, secret: &str) -> Result<Build, FileError> {
    let p = std::path::Path::new(path);
    let ext = p.extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase();
    if !FILE_TYPES.contains(&ext.as_str()) {
        return Err(FileError::Type);
    }
    let stamp = file_stamp(path);
    let meta = std::fs::metadata(path).map_err(|e| FileError::Read(e.to_string()))?;
    if meta.len() > MAX_HTML_BYTES {
        return Err(FileError::TooBig);
    }
    let bytes = std::fs::read(path).map_err(|e| FileError::Read(e.to_string()))?;
    let (name, bytes) = match ext.as_str() {
        "html" | "htm" => ("index.html".to_string(), bytes),
        "txt" | "md" | "csv" => {
            let title = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            let page = text_page(&title, &String::from_utf8_lossy(&bytes));
            if page.len() as u64 > MAX_HTML_BYTES {
                return Err(FileError::TooBig);
            }
            ("index.html".to_string(), page)
        }
        _ => {
            let stem = p.file_stem().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
            let safe: String = stem.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).take(60).collect();
            let safe = safe.trim_matches('-');
            (format!("{}.{ext}", if safe.is_empty() { "file" } else { safe }), bytes)
        }
    };
    Ok(Build {
        files: vec![(format!("{secret}/{name}"), bytes)],
        pages: vec![(path.to_string(), stamp)],
        skipped: Vec::new(),
    })
}

/// Everything a publication is made of, ready to send or to preview.
pub struct Build {
    /// (storage key, bytes), sub pages and images first, the first page last.
    pub files: Vec<(String, Vec<u8>)>,
    pub pages: Vec<(String, String)>,
    /// Titles of pages left out (encrypted).
    pub skipped: Vec<String>,
}

fn slugify(title: &str, id: &str) -> String {
    let mut s = String::new();
    for c in title.to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            s.push(c);
        } else if !s.ends_with('-') && !s.is_empty() {
            s.push('-');
        }
    }
    let s: String = s.trim_matches('-').chars().take(40).collect();
    let s = if s.is_empty() { "page".to_string() } else { s };
    let tail: String = id.chars().filter(char::is_ascii_alphanumeric).take(4).collect();
    format!("{}-{}", s.trim_matches('-'), tail)
}

fn fnv(bytes: &[u8]) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in bytes {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}")
}

/// Shrink an image for the web: at most 1600 px wide, JPEG for photos and PNG when it has
/// transparency. GIF and SVG are kept as they are. Returns the bytes and the file extension.
pub fn prepare_image(path: &str, bytes: Vec<u8>) -> Option<(Vec<u8>, &'static str)> {
    let ext = path.rsplit('.').next().map(str::to_ascii_lowercase).unwrap_or_default();
    match ext.as_str() {
        "gif" => return Some((bytes, "gif")),
        "svg" => return Some((bytes, "svg")),
        _ => {}
    }
    let img = image::load_from_memory(&bytes).ok()?;
    let keep_ext: &'static str = match ext.as_str() {
        "png" => "png",
        "webp" => "webp",
        _ => "jpg",
    };
    if img.width() <= MAX_IMAGE_WIDTH && bytes.len() < 700_000 {
        return Some((bytes, keep_ext));
    }
    let img = if img.width() > MAX_IMAGE_WIDTH {
        let h = (u64::from(img.height()) * u64::from(MAX_IMAGE_WIDTH) / u64::from(img.width())).max(1) as u32;
        img.resize_exact(MAX_IMAGE_WIDTH, h, image::imageops::FilterType::Lanczos3)
    } else {
        img
    };
    let mut out = Vec::new();
    if img.color().has_alpha() {
        img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png).ok()?;
        Some((out, "png"))
    } else {
        let rgb = img.to_rgb8();
        let enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 82);
        rgb.write_with_encoder(enc).ok()?;
        Some((out, "jpg"))
    }
}

struct Node {
    id: String,
    parent: Option<String>,
    slug: String,
}

fn collect(
    ws: &Workspace,
    id: &str,
    parent: Option<&str>,
    depth: usize,
    out: &mut Vec<Node>,
    skipped: &mut Vec<String>,
) {
    if out.len() >= MAX_PAGES || depth > 8 {
        return;
    }
    let Some(page) = ws.pages.get(id) else { return };
    if ws.is_encrypted(id) {
        skipped.push(page.meta.title.clone());
        return;
    }
    out.push(Node {
        id: id.to_string(),
        parent: parent.map(String::from),
        slug: if parent.is_none() { String::new() } else { slugify(&page.meta.title, id) },
    });
    for item in ws.children(Some(id)) {
        if let DocId::Page(cid) = item.doc {
            if !ws.pages.get(&cid).map(|p| p.meta.archived).unwrap_or(true) {
                collect(ws, &cid, Some(id), depth + 1, out, skipped);
            }
        }
    }
}

/// Build the files of a publication. With `preview`, images are embedded in the page and links
/// to other pages are left as text, so the result opens from a plain file.
pub fn build(
    ws: &Workspace,
    root: &str,
    with_children: bool,
    secret: &str,
    lang: &str,
    preview: bool,
) -> Result<Build, String> {
    let page = ws.pages.get(root).ok_or_else(|| "page not found".to_string())?;
    if ws.is_encrypted(root) {
        return Err("encrypted".into());
    }
    let mut nodes = Vec::new();
    let mut skipped = Vec::new();
    if with_children {
        collect(ws, root, None, 0, &mut nodes, &mut skipped);
    } else {
        nodes.push(Node { id: root.to_string(), parent: None, slug: String::new() });
    }
    let _ = page;
    let url_of = |n: &Node| if n.slug.is_empty() { format!("/{secret}/") } else { format!("/{secret}/{}/", n.slug) };
    let mut titles: BTreeMap<String, String> = BTreeMap::new();
    for n in &nodes {
        if let Some(p) = ws.pages.get(&n.id) {
            titles.entry(p.meta.title.clone()).or_insert_with(|| url_of(n));
        }
    }
    let nav = |n: &Node| {
        let p = ws.pages.get(&n.id);
        NavLink {
            title: p.map(|p| p.meta.title.clone()).unwrap_or_default(),
            icon: p.map(|p| p.meta.icon.clone()).unwrap_or_default(),
            url: url_of(n),
        }
    };

    let mut assets: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let mut memo: BTreeMap<String, Option<String>> = BTreeMap::new();
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    let mut pages = Vec::new();
    let mut first: Option<(String, Vec<u8>)> = None;

    for n in &nodes {
        let Some(p) = ws.pages.get(&n.id) else { continue };
        let mut image = |path: &str| -> Option<String> {
            if let Some(v) = memo.get(path) {
                return v.clone();
            }
            // the path is written in a page, which may come from a synced folder: never read outside it
            let res = notecraft_core::fsutil::confined_file(&ws.root, path)
                .and_then(|f| std::fs::read(f).ok())
                .and_then(|b| prepare_image(path, b))
                .map(|(bytes, ext)| {
                    if preview {
                        let mime = match ext {
                            "png" => "image/png",
                            "gif" => "image/gif",
                            "webp" => "image/webp",
                            "svg" => "image/svg+xml",
                            _ => "image/jpeg",
                        };
                        format!("data:{mime};base64,{}", notecraft_core::render::base64(&bytes))
                    } else {
                        let name = format!("{}.{ext}", fnv(&bytes));
                        assets.entry(name.clone()).or_insert(bytes);
                        format!("/{secret}/a/{name}")
                    }
                });
            memo.insert(path.to_string(), res.clone());
            res
        };
        let cover = match p.meta.cover.as_str() {
            "" => Cover::None,
            c => match c.strip_prefix("gradient:").and_then(|n| n.parse::<usize>().ok()) {
                Some(n) => Cover::Gradient(n),
                None => image(c).map(Cover::Image).unwrap_or(Cover::None),
            },
        };
        let og_image = match (&cover, preview) {
            (Cover::Image(u), false) => Some(format!("{HOST_MARK}{u}")),
            _ => None,
        };
        let mut crumbs = Vec::new();
        let mut up = n.parent.clone();
        while let Some(pid) = up {
            let Some(pn) = nodes.iter().find(|x| x.id == pid) else { break };
            crumbs.push(nav(pn));
            up = pn.parent.clone();
        }
        crumbs.reverse();
        let children: Vec<NavLink> =
            nodes.iter().filter(|c| c.parent.as_deref() == Some(n.id.as_str())).map(&nav).collect();
        let opts = Options {
            title: &p.meta.title,
            icon: &p.meta.icon,
            cover,
            font: &p.meta.font,
            small: p.meta.small_text,
            wide: p.meta.full_width,
            lang,
            crumbs: if preview { vec![] } else { crumbs },
            children: if preview { vec![] } else { children },
            og_image,
        };
        let link = |t: &str| if preview { None } else { titles.get(t).cloned() };
        let db = |_: &str| None;
        let diagram = |kind: &str, src: &str| -> Option<String> {
            if kind == "equation" {
                crate::svg_export::equation(src)
            } else {
                crate::svg_export::diagram(src)
            }
        };
        let mut hooks = Hooks { image: &mut image, link: &link, database: &db, diagram: &diagram };
        let html = render_page(&opts, &p.blocks, &mut hooks).into_bytes();
        pages.push((n.id.clone(), p.meta.updated.clone()));
        let key =
            if n.slug.is_empty() { format!("{secret}/index.html") } else { format!("{secret}/{}/index.html", n.slug) };
        if n.slug.is_empty() {
            first = Some((key, html));
        } else {
            files.push((key, html));
        }
    }
    for (name, bytes) in assets {
        files.insert(0, (format!("{secret}/a/{name}"), bytes));
    }
    if let Some(f) = first {
        files.push(f);
    }
    Ok(Build { files, pages, skipped })
}

/// The entry written down before anything is sent, so that an upload cut halfway can still be
/// removed. Empty stamps make it show as not up to date until the upload succeeds.
pub fn reserve(old: Option<&Entry>, secret: &str, with_children: bool, url: String, b: &Build) -> Entry {
    let mut e = old.cloned().unwrap_or_else(|| Entry {
        secret: secret.to_string(),
        with_children,
        url,
        name: String::new(),
        pages: Vec::new(),
        at: notecraft_core::now_string(),
        keys: Vec::new(),
    });
    e.with_children = with_children;
    for (id, _) in &b.pages {
        if !e.pages.iter().any(|(p, _)| p == id) {
            e.pages.push((id.clone(), String::new()));
        }
    }
    for (k, _) in &b.files {
        if !e.keys.contains(k) {
            e.keys.push(k.clone());
        }
    }
    e
}

/// The address a publication will have, when the host is already known.
pub fn expected_url(setup: Option<&SetupRec>, secret: &str, b: &Build) -> String {
    setup.map(|s| file_url(&s.host, secret, b)).unwrap_or_default()
}

// ----------------------------------------------------------------------------- the worker side

/// What a background job reports to the window.
pub enum Msg {
    /// `leftover`: files of an older version could not be removed.
    Published {
        root: String,
        entry: Entry,
        setup: SetupRec,
        leftover: bool,
    },
    Unpublished {
        root: String,
    },
    NeedSubdomain {
        account: String,
    },
    SubdomainSet,
    FilePublished {
        path: String,
        entry: Entry,
        setup: SetupRec,
        leftover: bool,
    },
    FileUnpublished {
        path: String,
    },
    /// Nothing was sent.
    Failed(String),
    /// The upload started and did not finish: some files may be online.
    Partial(String),
}

/// Where the files of publications are kept.
trait Remote: Sync {
    fn put(&self, key: &str, bytes: &[u8]) -> Result<(), PubError>;
    fn remove(&self, key: &str) -> Result<(), PubError>;
    fn keys(&self, prefix: &str) -> Result<Vec<String>, PubError>;
}

struct Live<'a>(&'a Cloudflare, &'a Setup);

impl Remote for Live<'_> {
    fn put(&self, key: &str, bytes: &[u8]) -> Result<(), PubError> {
        self.0.put(self.1, key, bytes)
    }
    fn remove(&self, key: &str) -> Result<(), PubError> {
        self.0.remove(self.1, key)
    }
    fn keys(&self, prefix: &str) -> Result<Vec<String>, PubError> {
        self.0.keys(self.1, prefix)
    }
}

/// The stored setup when there is one, else a new one. Also says which of the two it is.
fn get_setup(cf: &Cloudflare, cached: Option<&SetupRec>) -> Result<(Setup, bool), PubError> {
    match cached {
        Some(c) => Ok((c.to_setup(), true)),
        None => cf.setup().map(|s| (s, false)),
    }
}

fn fail(e: PubError, cf: &Cloudflare) -> Msg {
    match e {
        PubError::NeedSubdomain => match cf.account_id() {
            Ok(account) => Msg::NeedSubdomain { account },
            Err(e) => Msg::Failed(e.to_string()),
        },
        e => Msg::Failed(e.to_string()),
    }
}

fn content_ok(files: &[(String, Vec<u8>)], remote: &dyn Remote) -> Result<(), PubError> {
    // assets and sub pages in parallel, the first page last so a half sent page is never shown
    let (last, rest) = match files.split_last() {
        Some((l, r)) => (l, r),
        None => return Ok(()),
    };
    let n = 4usize.min(rest.len().max(1));
    let chunk = rest.len().div_ceil(n).max(1);
    let mut first_err: Option<PubError> = None;
    std::thread::scope(|sc| {
        let handles: Vec<_> = rest
            .chunks(chunk)
            .map(|part| {
                sc.spawn(move || -> Result<(), PubError> {
                    for (k, b) in part {
                        remote.put(k, b)?;
                    }
                    Ok(())
                })
            })
            .collect();
        for h in handles {
            if let Ok(Err(e)) = h.join() {
                first_err.get_or_insert(e);
            }
        }
    });
    if let Some(e) = first_err {
        return Err(e);
    }
    remote.put(&last.0, &last.1)
}

/// After an update: remove what the new version no longer has. Returns the keys that could not be
/// removed, and whether anything may be left online.
fn drop_old(
    remote: &dyn Remote,
    secret: &str,
    previous: &[String],
    files: &[(String, Vec<u8>)],
) -> (Vec<String>, bool) {
    let listed = remote.keys(&format!("{secret}/"));
    let unsure = listed.is_err();
    let mut old: std::collections::BTreeSet<String> = listed.unwrap_or_default().into_iter().collect();
    old.extend(previous.iter().cloned());
    for (k, _) in files {
        old.remove(k);
    }
    let failed: Vec<String> = old.into_iter().filter(|k| remote.remove(k).is_err()).collect();
    let left = unsure || !failed.is_empty();
    (failed, left)
}

/// Remove every file of a publication: those listed and those known to have been sent (a recent
/// upload may not be listed yet). Every file is tried; any refusal is an error.
fn remove_publication(remote: &dyn Remote, secret: &str, known: &[String]) -> Result<(), PubError> {
    let mut all: std::collections::BTreeSet<String> = remote.keys(&format!("{secret}/"))?.into_iter().collect();
    all.extend(known.iter().cloned());
    let mut first_err = None;
    for k in &all {
        if let Err(e) = remote.remove(k) {
            first_err.get_or_insert(e);
        }
    }
    first_err.map_or(Ok(()), Err)
}

/// What a successful upload leaves: where it went and what has to be written down.
struct Sent {
    setup: Setup,
    keys: Vec<String>,
    leftover: bool,
}

/// Send the files under their secret, then remove what an older version left behind.
fn send(
    token: &str,
    cached: Option<SetupRec>,
    secret: &str,
    previous: &[String],
    b: &mut Build,
    rendered: bool,
) -> Result<Sent, Box<Msg>> {
    let cf = Cloudflare::new(token, notecraft_ai::Timeouts::default());
    let (mut setup, from_cache) = match get_setup(&cf, cached.as_ref().filter(|c| c.is_current())) {
        Ok(v) => v,
        Err(e) => return Err(Box::new(fail(e, &cf))),
    };
    let fill = |files: &mut Vec<(String, Vec<u8>)>, host: &str| {
        for (k, bytes) in files.iter_mut() {
            // only rewrite when the mark is there: a published file must arrive byte for byte
            if rendered && k.ends_with(".html") && bytes.windows(HOST_MARK.len()).any(|w| w == HOST_MARK.as_bytes()) {
                let text = String::from_utf8_lossy(bytes).replace(HOST_MARK, host);
                *bytes = text.into_bytes();
            }
        }
    };
    fill(&mut b.files, &setup.host);
    let mut res = content_ok(&b.files, &Live(&cf, &setup));
    if res.is_err() && from_cache {
        // the stored setup may be out of date (namespace removed): set up again once
        match cf.setup() {
            Ok(s) => {
                fill(&mut b.files, &s.host);
                setup = s;
                res = content_ok(&b.files, &Live(&cf, &setup));
            }
            Err(e) => return Err(Box::new(Msg::Partial(e.to_string()))),
        }
    }
    if let Err(e) = res {
        return Err(Box::new(Msg::Partial(e.to_string())));
    }
    let (failed, leftover) = drop_old(&Live(&cf, &setup), secret, previous, &b.files);
    let mut keys: Vec<String> = b.files.iter().map(|(k, _)| k.clone()).collect();
    keys.extend(failed);
    Ok(Sent { setup, keys, leftover })
}

/// Send a publication (new or an update of the same address).
pub fn run_publish(
    token: &str,
    cached: Option<SetupRec>,
    root: &str,
    with_children: bool,
    secret: &str,
    previous: &[String],
    mut b: Build,
) -> Msg {
    let sent = match send(token, cached, secret, previous, &mut b, true) {
        Ok(s) => s,
        Err(m) => return *m,
    };
    let entry = Entry {
        secret: secret.to_string(),
        with_children,
        url: format!("{}/{secret}/", sent.setup.host),
        name: String::new(),
        pages: b.pages,
        at: notecraft_core::now_string(),
        keys: sent.keys,
    };
    let setup = SetupRec::from_setup(&sent.setup);
    Msg::Published { root: root.to_string(), entry, setup, leftover: sent.leftover }
}

/// Send one HTML file (new or an update of the same address).
pub fn run_publish_file(
    token: &str,
    cached: Option<SetupRec>,
    path: &str,
    secret: &str,
    previous: &[String],
    mut b: Build,
) -> Msg {
    let sent = match send(token, cached, secret, previous, &mut b, false) {
        Ok(s) => s,
        Err(m) => return *m,
    };
    let entry = Entry {
        secret: secret.to_string(),
        with_children: false,
        url: file_url(&sent.setup.host, secret, &b),
        name: String::new(),
        pages: b.pages,
        at: notecraft_core::now_string(),
        keys: sent.keys,
    };
    let setup = SetupRec::from_setup(&sent.setup);
    Msg::FilePublished { path: path.to_string(), entry, setup, leftover: sent.leftover }
}

/// Take a publication down: every key under its secret goes.
pub fn run_unpublish(token: &str, cached: Option<SetupRec>, root: &str, secret: &str, known: &[String]) -> Msg {
    match take_down(token, cached, secret, known) {
        Ok(()) => Msg::Unpublished { root: root.to_string() },
        Err(m) => *m,
    }
}

pub fn run_unpublish_file(token: &str, cached: Option<SetupRec>, path: &str, secret: &str, known: &[String]) -> Msg {
    match take_down(token, cached, secret, known) {
        Ok(()) => Msg::FileUnpublished { path: path.to_string() },
        Err(m) => *m,
    }
}

fn take_down(token: &str, cached: Option<SetupRec>, secret: &str, known: &[String]) -> Result<(), Box<Msg>> {
    let cf = Cloudflare::new(token, notecraft_ai::Timeouts::default());
    // removing does not depend on the Worker: no need to deploy it again first
    let (setup, _) = match get_setup(&cf, cached.as_ref()) {
        Ok(v) => v,
        Err(e) => return Err(Box::new(fail(e, &cf))),
    };
    remove_publication(&Live(&cf, &setup), secret, known).map_err(|e| Box::new(Msg::Failed(e.to_string())))
}

pub fn run_set_subdomain(token: &str, account: &str, name: &str) -> Msg {
    let cf = Cloudflare::new(token, notecraft_ai::Timeouts::default());
    match cf.set_subdomain(account, name) {
        Ok(()) => Msg::SubdomainSet,
        Err(e) => Msg::Failed(e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_moved_workspace_keeps_its_publications() {
        let dir = tempfile::tempdir().unwrap();
        let here = dir.path().display().to_string();
        let entry = |secret: &str| Entry {
            secret: secret.into(),
            with_children: false,
            url: String::new(),
            name: String::new(),
            pages: Vec::new(),
            at: String::new(),
            keys: Vec::new(),
        };
        let mut s = Store::default();
        s.set("/gone/notes", "mine", entry("a"));
        s.set("/gone/notes", "unknown", entry("b"));
        s.set("/Volumes/usb/notes", "mine", entry("c"));
        assert_eq!(s.adopt(&here, |id| id == "mine"), 1);
        assert_eq!(s.get(&here, "mine").unwrap().secret, "a");
        assert!(s.get("/gone/notes", "unknown").is_some());
        assert!(s.get("/Volumes/usb/notes", "mine").is_some());
        // looked at once only
        s.set("/gone/other", "mine", entry("d"));
        assert_eq!(s.adopt(&here, |_| true), 0);
    }

    #[test]
    fn a_setup_made_with_another_worker_is_done_again() {
        let old: SetupRec = serde_json::from_str(r#"{"account":"a","namespace":"n","host":"h"}"#).unwrap();
        assert!(!old.is_current());
        assert!(SetupRec::from_setup(&old.to_setup()).is_current());
    }

    #[test]
    fn a_file_is_sent_as_it_is_or_refused() {
        let dir = tempfile::tempdir().unwrap();
        let page = dir.path().join("Plan.HTML");
        let bytes = [b"<!doctype html>".as_slice(), &[0xE9, 0xFF]].concat();
        std::fs::write(&page, &bytes).unwrap();
        let path = page.display().to_string();
        let b = build_file(&path, "s3cr3t").unwrap();
        assert_eq!(b.files, vec![("s3cr3t/index.html".to_string(), bytes)]);
        let e = Entry {
            secret: "s3cr3t".into(),
            with_children: false,
            url: String::new(),
            name: String::new(),
            pages: b.pages,
            at: String::new(),
            keys: Vec::new(),
        };
        assert!(!file_changed(&path, &e));
        std::fs::write(&page, b"<p>new</p>").unwrap();
        assert!(file_changed(&path, &e));
        let other = dir.path().join("a.docx");
        std::fs::write(&other, b"x").unwrap();
        assert!(matches!(build_file(&other.display().to_string(), "s"), Err(FileError::Type)));
        assert!(matches!(build_file("/nowhere/x.html", "s"), Err(FileError::Read(_))));
    }

    #[test]
    fn a_pdf_keeps_its_name_and_text_is_escaped_in_a_page() {
        let dir = tempfile::tempdir().unwrap();
        let pdf = dir.path().join("Rapport été (v2).PDF");
        std::fs::write(&pdf, b"%PDF-1.7").unwrap();
        let b = build_file(&pdf.display().to_string(), "k").unwrap();
        assert_eq!(b.files[0].0, "k/rapport--t---v2.pdf");
        assert_eq!(file_url("https://h", "k", &b), "https://h/k/rapport--t---v2.pdf");
        let txt = dir.path().join("n.md");
        std::fs::write(&txt, "<script>x</script>").unwrap();
        let b = build_file(&txt.display().to_string(), "k").unwrap();
        let page = String::from_utf8(b.files[0].1.clone()).unwrap();
        assert!(page.contains("&lt;script&gt;") && !page.contains("<script>"));
        assert_eq!(file_url("https://h", "k", &b), "https://h/k/");
    }

    #[test]
    fn an_older_record_without_files_still_loads() {
        let s: Store = serde_json::from_str(r#"{"setup":null,"sites":{}}"#).unwrap();
        assert!(s.files.is_empty());
    }

    #[test]
    fn a_damaged_record_is_set_aside_and_the_previous_one_used() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("publications.json");
        let mut s = Store::load_from(&path);
        assert_eq!(s.problem, None);
        let b = Build { files: vec![("k/index.html".into(), vec![])], pages: vec![], skipped: vec![] };
        s.files.insert("/a.html".into(), reserve(None, "k", false, String::new(), &b));
        s.save_to(&path).unwrap();
        s.save_to(&path).unwrap();
        std::fs::write(&path, "{cut").unwrap();
        let back = Store::load_from(&path);
        assert_eq!(back.problem, Some(Problem::Recovered));
        assert_eq!(back.files["/a.html"].secret, "k");
        let aside = std::fs::read_dir(dir.path())
            .unwrap()
            .flatten()
            .any(|f| f.file_name().to_string_lossy().contains("damaged-"));
        assert!(aside, "the damaged file is kept");
        std::fs::remove_file(backup_path(&path)).unwrap();
        std::fs::write(&path, "{cut").unwrap();
        assert_eq!(Store::load_from(&path).problem, Some(Problem::Damaged));
        // a record that cannot be read is never written over
        std::fs::write(&path, [0xFF, 0xFE]).unwrap();
        let locked = Store::load_from(&path);
        assert_eq!(locked.problem, Some(Problem::Unreadable));
        assert!(locked.save_to(&path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), [0xFF, 0xFE]);
    }

    #[test]
    fn a_page_is_found_live_as_a_root_or_inside_a_section() {
        let b = Build {
            files: vec![],
            pages: vec![("root".into(), String::new()), ("child".into(), String::new())],
            skipped: vec![],
        };
        let mut s = Store::default();
        s.set("/w", "root", reserve(None, "k", true, String::new(), &b));
        let ids = |id: &str| HashSet::from([id.to_string()]);
        assert_eq!(s.roots_with("/w", &ids("child")), vec!["root"]);
        assert_eq!(s.roots_with("/w", &ids("root")), vec!["root"]);
        assert!(s.roots_with("/w", &ids("other")).is_empty());
        assert!(s.roots_with("/elsewhere", &ids("root")).is_empty());
    }

    #[test]
    fn what_is_about_to_be_sent_is_written_down_first() {
        let b = Build {
            files: vec![("k/a/1.png".into(), vec![]), ("k/index.html".into(), vec![])],
            pages: vec![("p1".into(), "now".into())],
            skipped: vec![],
        };
        let new = reserve(None, "k", true, String::new(), &b);
        assert_eq!(new.keys, vec!["k/a/1.png", "k/index.html"]);
        assert_eq!(new.pages, vec![("p1".to_string(), String::new())]);
        let mut old = new.clone();
        old.pages = vec![("p1".into(), "before".into())];
        old.keys = vec!["k/old/index.html".into()];
        let again = reserve(Some(&old), "k", false, String::new(), &b);
        assert_eq!(again.keys.len(), 3);
        assert_eq!(again.pages, old.pages);
    }

    /// A store of files in memory; `listed` can lag behind, and some keys can refuse removal.
    #[derive(Default)]
    struct Fake {
        listed: Vec<String>,
        refuses: Vec<String>,
        list_fails: bool,
        removed: std::sync::Mutex<Vec<String>>,
    }

    impl Remote for Fake {
        fn put(&self, _: &str, _: &[u8]) -> Result<(), PubError> {
            Ok(())
        }
        fn remove(&self, key: &str) -> Result<(), PubError> {
            if self.refuses.iter().any(|k| k == key) {
                return Err(PubError::Network("down".into()));
            }
            self.removed.lock().unwrap().push(key.to_string());
            Ok(())
        }
        fn keys(&self, _: &str) -> Result<Vec<String>, PubError> {
            if self.list_fails {
                return Err(PubError::Network("down".into()));
            }
            Ok(self.listed.clone())
        }
    }

    #[test]
    fn taking_down_removes_unlisted_files_and_reports_refusals() {
        let known = vec!["k/new.png".to_string()];
        let f = Fake { listed: vec!["k/index.html".into()], ..Default::default() };
        remove_publication(&f, "k", &known).unwrap();
        assert_eq!(*f.removed.lock().unwrap(), vec!["k/index.html", "k/new.png"]);
        let f =
            Fake { listed: vec!["k/index.html".into()], refuses: vec!["k/index.html".into()], ..Default::default() };
        assert!(remove_publication(&f, "k", &known).is_err());
        assert_eq!(*f.removed.lock().unwrap(), vec!["k/new.png"], "the others are still removed");
    }

    #[test]
    fn an_update_says_when_old_files_stay_online() {
        let files = vec![("k/index.html".to_string(), vec![])];
        let previous = vec!["k/gone/index.html".to_string(), "k/index.html".to_string()];
        let f = Fake::default();
        assert_eq!(drop_old(&f, "k", &previous, &files), (vec![], false));
        assert_eq!(*f.removed.lock().unwrap(), vec!["k/gone/index.html"]);
        let f = Fake { refuses: vec!["k/gone/index.html".into()], ..Default::default() };
        assert_eq!(drop_old(&f, "k", &previous, &files), (vec!["k/gone/index.html".to_string()], true));
        let f = Fake { list_fails: true, ..Default::default() };
        assert!(drop_old(&f, "k", &previous, &files).1);
    }

    #[test]
    fn slugs_are_plain_and_unique_by_id() {
        assert_eq!(slugify("Été à Paris !", "ab12cd34"), "t-paris-ab12");
        assert_eq!(slugify("???", "x"), "page-x");
    }

    #[test]
    fn small_images_are_kept_and_big_ones_shrunk() {
        let mut img = image::RgbImage::new(2400, 100);
        for p in img.pixels_mut() {
            *p = image::Rgb([200, 30, 30]);
        }
        let mut png = Vec::new();
        image::DynamicImage::ImageRgb8(img)
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let (out, ext) = prepare_image("a.png", png).unwrap();
        assert_eq!(ext, "jpg");
        let back = image::load_from_memory(&out).unwrap();
        assert_eq!(back.width(), 1600);
        let tiny = image::DynamicImage::ImageRgb8(image::RgbImage::new(10, 10));
        let mut small = Vec::new();
        tiny.write_to(&mut std::io::Cursor::new(&mut small), image::ImageFormat::Png).unwrap();
        let (o2, e2) = prepare_image("b.png", small.clone()).unwrap();
        assert_eq!((o2, e2), (small, "png"));
        assert!(prepare_image("c.png", b"not an image".to_vec()).is_none());
    }

    #[test]
    fn a_published_page_never_carries_a_file_from_outside_the_workspace() {
        use notecraft_core::blocks::{Block, BlockKind};
        let dir = tempfile::tempdir().unwrap();
        let secret_bytes = b"GIF89a-PUBLISH-SECRET-OUTSIDE-4410";
        std::fs::write(dir.path().join("private.gif"), secret_bytes).unwrap();
        let mut ws = Workspace::open_at(dir.path().join("w"), dir.path().join("idx/i.db")).unwrap();
        std::fs::create_dir_all(ws.root.join("assets")).unwrap();
        std::fs::write(ws.root.join("assets/ok.gif"), b"GIF89a-INSIDE").unwrap();
        let root = ws.create_page(None, "Synced").unwrap();
        let outside = dir.path().join("private.gif").display().to_string();
        let mut paths = vec!["../private.gif".to_string(), outside, "assets/ok.gif".to_string()];
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(dir.path().join("private.gif"), ws.root.join("assets/link.gif")).unwrap();
            paths.push("assets/link.gif".into());
        }
        {
            let b = ws.blocks_mut(&DocId::Page(root.clone())).unwrap();
            for p in paths {
                b.push(Block::new(BlockKind::Image { path: p }, ""));
            }
        }
        for preview in [true, false] {
            let built = build(&ws, &root, false, "s3cr3t", "en", preview).unwrap();
            let mut all: Vec<u8> = built.pages.iter().flat_map(|(_, h)| h.as_bytes().to_vec()).collect();
            for (_, bytes) in &built.files {
                all.extend_from_slice(bytes);
            }
            let text = String::from_utf8_lossy(&all).to_string();
            let leaked = notecraft_core::render::base64(secret_bytes);
            assert!(!text.contains("PUBLISH-SECRET") && !text.contains(&leaked[..24]), "preview {preview}");
            let inside = notecraft_core::render::base64(b"GIF89a-INSIDE");
            assert!(
                text.contains("INSIDE") || text.contains(&inside[..12]),
                "the image inside is kept (preview {preview})"
            );
        }
    }

    /// Real round trip against Cloudflare with a demo workspace (needs the token in the Keychain):
    /// `cargo test -p notecraft-app publish::tests::live -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn live() {
        use notecraft_core::blocks::{Block, BlockKind};
        let dir = tempfile::tempdir().unwrap();
        let idx = dir.path().join("idx");
        let mut ws = Workspace::open_at(dir.path().join("w"), idx.join("i.db")).unwrap();
        let root = ws.create_page(None, "Démo publication").unwrap();
        let child = ws.create_page(Some(&root), "Sous-page démo").unwrap();
        {
            let b = ws.blocks_mut(&DocId::Page(root.clone())).unwrap();
            b.clear();
            b.push(Block::new(BlockKind::Heading(1), "Titre de section"));
            b.push(Block::new(BlockKind::Paragraph, "Un **texte** de démonstration avec [[Sous-page démo]]."));
            b.push(Block::new(BlockKind::Callout { icon: "💡".into() }, "Une note"));
        }
        {
            let b = ws.blocks_mut(&DocId::Page(child.clone())).unwrap();
            b.clear();
            b.push(Block::new(BlockKind::Paragraph, "Contenu de la sous-page."));
        }
        let token = notecraft_ai::keychain::load_item(notecraft_ai::keychain::PUBLISH_TOKEN_ACCOUNT).expect("token");
        let secret = notecraft_ai::publish::new_secret();
        let built = build(&ws, &root, true, &secret, "fr", false).unwrap();
        assert_eq!(built.pages.len(), 2);
        let (url, setup) = match run_publish(&token, Store::load().setup, &root, true, &secret, &[], built) {
            Msg::Published { entry, setup, .. } => (entry.url, setup),
            Msg::Failed(e) => panic!("{e}"),
            _ => panic!("unexpected"),
        };
        let code = |u: &str| {
            let o = std::process::Command::new("curl")
                .args(["-s", "-o", "/dev/null", "-w", "%{http_code}", "-m", "10", u])
                .output()
                .unwrap();
            String::from_utf8_lossy(&o.stdout).to_string()
        };
        println!("URL {url}");
        std::thread::sleep(std::time::Duration::from_secs(3));
        println!("published: {}", code(&url));
        let body = std::process::Command::new("curl").args(["-s", "-m", "10", &url]).output().unwrap();
        let html = String::from_utf8_lossy(&body.stdout);
        assert!(html.contains("Titre de section") && html.contains("Sous-page démo"));
        let t0 = std::time::Instant::now();
        match run_unpublish(&token, Some(setup), &root, &secret, &[]) {
            Msg::Unpublished { .. } => {}
            Msg::Failed(e) => panic!("{e}"),
            _ => panic!("unexpected"),
        }
        loop {
            let c = code(&url);
            println!("{:>3}s after unpublish: {c}", t0.elapsed().as_secs());
            if c == "404" || t0.elapsed().as_secs() > 120 {
                assert_eq!(c, "404");
                break;
            }
            std::thread::sleep(std::time::Duration::from_secs(5));
        }
    }
}
