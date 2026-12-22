//! Moves a workspace written in format 1 (every page flat in `pages/`, named
//! `slug-id.md`) to format 2 (see [`crate::layout`]), without losing anything:
//!
//! 1. every file is first copied outside the notes folder and compared byte for byte;
//! 2. the new tree is built next to the old one, which is not touched;
//! 3. the two are compared: same files, same content, same pages;
//! 4. only then are they swapped. Any failure leaves the notes as they were.
//!
//! The copy made in step 1 is never removed by the app.

use super::loading::{is_hidden, load_pages};
use super::{DBS_DIR, PAGES_DIR};
use crate::fsutil::rel_string;
use crate::page::Page;
use crate::{frontmatter, layout, sync, Error, Result};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

/// Work folder inside the notes folder; it only exists while an upgrade runs.
const WORK: &str = ".layout-upgrade";
const MOVED: [&str; 2] = [PAGES_DIR, DBS_DIR];

/// Upgrade the workspace when it needs it. A failure is reported in `warnings`
/// (the workspace then opens read-only) and leaves the files as they were.
pub(super) fn upgrade_if_needed(root: &Path, data_dir: &Path, warnings: &mut Vec<String>) {
    if !root.join(WORK).exists() && !needed(root) {
        return;
    }
    if let Err(e) = locked_upgrade(root, data_dir) {
        let message = format!("{} {e}", crate::UPGRADE_FAILED);
        crate::log::warn(&message);
        warnings.push(message);
    }
}

fn locked_upgrade(root: &Path, data_dir: &Path) -> Result<()> {
    fs::create_dir_all(data_dir)?;
    // one process at a time (the app and the MCP server open the same folder)
    let lock = fs::File::create(data_dir.join("upgrade.lock"))?;
    lock.lock()?;
    recover(root)?;
    if needed(root) {
        if let Err(e) = run(root, data_dir) {
            recover(root)?;
            return Err(e);
        }
    }
    Ok(())
}

/// A page file still named `slug-id.md` and written before format 2.
fn needed(root: &Path) -> bool {
    let Ok(dir) = fs::read_dir(root.join(PAGES_DIR)) else { return false };
    dir.flatten().map(|e| e.path()).any(|path| {
        let stem = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        if !stem.contains('-') || path.extension().is_none_or(|e| e != "md") || is_hidden(&path) {
            return false;
        }
        let Ok(text) = fs::read_to_string(&path) else { return false };
        let (Some(yaml), _) = frontmatter::split(&text) else { return false };
        frontmatter::declared_format(yaml) < 2
            && yaml
                .lines()
                .find_map(|l| l.strip_prefix("id:"))
                .map(|id| id.trim().trim_matches(['\'', '"']))
                .is_some_and(|id| !id.is_empty() && stem.ends_with(&format!("-{id}")))
    })
}

/// Undo an upgrade that was interrupted before it was complete.
fn recover(root: &Path) -> Result<()> {
    let work = root.join(WORK);
    if !work.exists() {
        return Ok(());
    }
    if !work.join("done").exists() {
        for name in MOVED {
            let old = work.join("old").join(name);
            if !old.is_dir() {
                continue;
            }
            let now = root.join(name);
            if now.exists() {
                fs::rename(&now, work.join(format!("aborted-{name}")))?;
            }
            fs::rename(&old, &now)?;
        }
    }
    fs::remove_dir_all(&work)?;
    Ok(())
}

/// Every file and folder below `dir`, relative to `root`, hidden ones included. Links are not followed.
fn walk(root: &Path, dir: &Path, files: &mut Vec<String>, dirs: &mut Vec<String>) -> Result<()> {
    if !dir.exists() {
        return Ok(());
    }
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let kind = entry.file_type()?;
        if kind.is_symlink() {
            return Err(Error::Invalid(format!("{} is a link; move it out of the notes first", path.display())));
        }
        if kind.is_dir() {
            dirs.push(rel_string(root, &path));
            walk(root, &path, files, dirs)?;
        } else {
            files.push(rel_string(root, &path));
        }
    }
    Ok(())
}

fn copy_verified(from: &Path, to: &Path) -> Result<()> {
    if let Some(dir) = to.parent() {
        fs::create_dir_all(dir)?;
    }
    fs::copy(from, to)?;
    if fs::read(from)? != fs::read(to)? {
        return Err(Error::Invalid(format!("the copy of {} differs from the original", from.display())));
    }
    Ok(())
}

/// The same text with `format: 2` in its front matter.
fn with_format(text: &str) -> String {
    let (Some(yaml), body) = frontmatter::split(text) else { return text.to_string() };
    let line = format!("format: {}\n", crate::FORMAT_VERSION);
    let head = &text[..text.len() - body.len()];
    let mut new_yaml = line.clone();
    for l in yaml.split_inclusive('\n') {
        if !l.starts_with("format:") {
            new_yaml.push_str(l);
        }
    }
    format!("{}{body}", head.replacen(yaml, &new_yaml, 1))
}

/// What must not change between the old and the new file.
fn content(text: &str) -> String {
    layout::from_disk(&with_format(text))
}

/// Number of folders between the workspace root and the file.
fn depth(rel: &str) -> usize {
    rel.matches('/').count()
}

/// Write a new file, never over an existing one.
fn create(path: &Path, bytes: &[u8]) -> Result<()> {
    use std::io::Write;
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let mut f = fs::OpenOptions::new().write(true).create_new(true).open(path)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    Ok(())
}

fn stamps(root: &Path, files: &[String]) -> Vec<Option<sync::FileStamp>> {
    files.iter().map(|f| sync::FileStamp::of(&root.join(f))).collect()
}

fn run(root: &Path, data_dir: &Path) -> Result<()> {
    let waiting = sync::pending_downloads(root);
    if waiting > 0 {
        return Err(Error::Invalid(format!("{waiting} file(s) are not downloaded yet")));
    }
    let (mut files, mut dirs) = (Vec::new(), Vec::new());
    for name in MOVED {
        walk(root, &root.join(name), &mut files, &mut dirs)?;
    }
    for f in files.iter().filter(|f| f.ends_with(".md")) {
        let text = fs::read(root.join(f))?;
        let text = String::from_utf8_lossy(&text);
        if let (Some(yaml), _) = frontmatter::split(&text) {
            if frontmatter::declared_format(yaml) > crate::FORMAT_VERSION {
                return Ok(()); // written by a newer version: leave it all alone
            }
        }
    }
    let before = stamps(root, &files);

    // 1. a copy outside the notes folder, checked byte for byte
    let stamp: String = crate::now_string().chars().filter(|c| c.is_ascii_digit() || *c == 'T').collect();
    let backup = crate::fsutil::unique_path(&data_dir.join("upgrades"), &stamp, "");
    let (mut assets, mut asset_dirs) = (Vec::new(), Vec::new());
    walk(root, &root.join(super::ASSETS_DIR), &mut assets, &mut asset_dirs)?;
    for rel in files.iter().chain(&assets) {
        copy_verified(&root.join(rel), &backup.join(rel))?;
    }

    // 2. the new tree, next to the old one
    let new = root.join(WORK).join("new");
    for name in MOVED {
        fs::create_dir_all(new.join(name))?;
    }
    for d in dirs.iter().filter(|d| d.starts_with(DBS_DIR)) {
        fs::create_dir_all(new.join(d))?;
    }
    let (mut warnings, mut conflicts) = (Vec::new(), Vec::new());
    let pages: BTreeMap<String, Page> =
        load_pages(&root.join(PAGES_DIR), &mut warnings, &mut conflicts, &mut Default::default());
    let page_files: BTreeMap<String, String> =
        pages.values().filter_map(|p| Some((rel_string(root, p.path.as_deref()?), p.meta.id.clone()))).collect();
    let mut moves: Vec<(String, String)> = Vec::new();

    // everything that is not a page keeps its place; rows and templates get the new links
    for rel in files.iter().filter(|f| !page_files.contains_key(*f)) {
        let bytes = fs::read(root.join(rel))?;
        let document = rel.starts_with(DBS_DIR) && rel.ends_with(".md") && depth(rel) == 3;
        match std::str::from_utf8(&bytes) {
            Ok(text) if document => create(&new.join(rel), layout::to_disk(&content(text), 3).as_bytes())?,
            _ => create(&new.join(rel), &bytes)?,
        }
        moves.push((rel.clone(), rel.clone()));
    }

    // pages, parents before their children
    let mut children: BTreeMap<Option<&str>, Vec<&Page>> = BTreeMap::new();
    for p in pages.values() {
        let parent = p.meta.parent.as_deref().filter(|id| pages.contains_key(*id));
        children.entry(parent).or_default().push(p);
    }
    for list in children.values_mut() {
        list.sort_by(|a, b| a.meta.order.total_cmp(&b.meta.order).then_with(|| a.meta.id.cmp(&b.meta.id)));
    }
    let mut queue: Vec<(Option<&str>, String)> = vec![(None, PAGES_DIR.to_string())];
    let mut placed: BTreeSet<&str> = BTreeSet::new();
    while let Some((parent, dir)) = queue.pop() {
        for p in children.get(&parent).into_iter().flatten() {
            let folder = place(root, &new, &dir, p, &mut moves)?;
            placed.insert(p.meta.id.as_str());
            queue.push((Some(p.meta.id.as_str()), folder));
        }
    }
    // pages caught in a loop of parents go to the top
    for p in pages.values().filter(|p| !placed.contains(p.meta.id.as_str())) {
        place(root, &new, PAGES_DIR, p, &mut moves)?;
    }

    // 3. same files, same content, same pages
    let (mut new_files, mut new_dirs) = (Vec::new(), Vec::new());
    walk(&new, &new, &mut new_files, &mut new_dirs)?;
    if new_files.len() != files.len() || moves.len() != files.len() {
        return Err(Error::Invalid(format!("{} files before, {} after", files.len(), new_files.len())));
    }
    for (from, to) in &moves {
        let a = fs::read(root.join(from))?;
        let b = fs::read(new.join(to))?;
        let same = a == b
            || match (std::str::from_utf8(&a), std::str::from_utf8(&b)) {
                (Ok(a), Ok(b)) => content(a) == content(b) && layout::to_disk(&content(b), depth(to)) == b,
                _ => false,
            };
        if !same {
            return Err(Error::Invalid(format!("{from} would not be identical as {to}")));
        }
    }
    let after = load_pages(&new.join(PAGES_DIR), &mut Vec::new(), &mut Vec::new(), &mut Default::default());
    if !after.keys().eq(pages.keys()) {
        return Err(Error::Invalid(format!("{} pages before, {} after", pages.len(), after.len())));
    }
    if stamps(root, &files) != before {
        return Err(Error::Invalid("the notes changed during the upgrade; open them again".into()));
    }

    // 4. swap
    let old = root.join(WORK).join("old");
    fs::create_dir_all(&old)?;
    for name in MOVED {
        let now = root.join(name);
        if now.exists() {
            fs::rename(&now, old.join(name))?;
        }
        fs::rename(new.join(name), &now)?;
    }
    fs::write(root.join(WORK).join("done"), b"")?;
    fs::remove_dir_all(root.join(WORK))?;

    let report: String = moves.iter().map(|(a, b)| format!("{a} -> {b}\n")).collect();
    let _ = fs::write(backup.join("report.txt"), report);
    crate::log::info(&format!(
        "notes moved to format {}: {} pages, {} files; copy of the previous files in {}",
        crate::FORMAT_VERSION,
        pages.len(),
        files.len(),
        backup.display()
    ));
    Ok(())
}

/// Write one page at its new place; returns the folder of its children.
fn place(root: &Path, new: &Path, dir: &str, page: &Page, moves: &mut Vec<(String, String)>) -> Result<String> {
    let path = page.path.as_deref().ok_or_else(|| Error::NotFound(page.meta.id.clone()))?;
    let stem = layout::file_stem(&page.meta.title);
    let mut n = 1;
    let folder = loop {
        let name = if n == 1 { stem.clone() } else { format!("{stem} {n}") };
        let folder = format!("{dir}/{name}");
        if !new.join(format!("{folder}.md")).exists() && !new.join(&folder).exists() {
            break folder;
        }
        n += 1;
    };
    let to = format!("{folder}.md");
    let text = fs::read_to_string(path)?;
    create(&new.join(&to), layout::to_disk(&content(&text), depth(&to)).as_bytes())?;
    moves.push((rel_string(root, path), to));
    Ok(folder)
}
