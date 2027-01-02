//! Reminders while the application is closed: a read-only look at the files, and a ledger of what has
//! already been announced, shared with the running application so that nothing rings twice.
//!
//! Nothing here writes inside the workspace. It does not go through [`crate::Workspace::open`], which
//! upgrades, indexes and tidies files.

use crate::database::{RowMeta, Schema};
use crate::page::PageMeta;
use crate::{frontmatter, fsutil, kanban, reminder, sync};
use jiff::civil::Date;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::io::{self, BufRead};
use std::path::{Path, PathBuf};

/// A reminder as the files hold it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pending {
    /// The page id, or `database/row`.
    pub id: String,
    pub title: String,
    /// Locked or encrypted, itself or through what holds it: the title is not to be shown.
    pub private: bool,
    pub when: String,
    pub repeat: String,
    pub remind_day: u8,
}

/// The ledger key of one occurrence of a reminder.
pub fn key(id: &str, when: &str) -> String {
    format!("{id}|{when}")
}

/// The front matter alone: the rest of the file is not read.
fn head(path: &Path) -> Option<String> {
    let mut lines = io::BufReader::new(fs::File::open(path).ok()?);
    let mut text = String::new();
    if lines.read_line(&mut text).ok()? == 0 || text.trim_start_matches('\u{feff}').trim_end() != "---" {
        return None;
    }
    loop {
        let from = text.len();
        if lines.read_line(&mut text).ok()? == 0 {
            break;
        }
        if matches!(text[from..].trim_end(), "---" | "...") {
            break;
        }
    }
    frontmatter::split(&text).0.map(str::to_string)
}

/// Markdown files below `dir`; symbolic links and hidden files are left alone.
fn markdown(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        if e.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        let path = e.path();
        match e.file_type() {
            Ok(t) if t.is_dir() && depth > 0 => markdown(&path, depth - 1, out),
            Ok(t) if t.is_file() && path.extension().is_some_and(|x| x == "md") => out.push(path),
            _ => {}
        }
    }
}

/// The originals before the copies a sync tool made of them, so that the first of an id wins.
fn originals_first(files: &mut [PathBuf]) {
    files.sort_by_cached_key(|p| {
        let stem = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        (sync::looks_like_conflict_copy(&stem), p.clone())
    });
}

/// What holds a document and whether it protects what is inside.
#[derive(Default)]
struct Holders(HashMap<String, (Option<String>, bool)>);

impl Holders {
    fn private(&self, id: &str) -> bool {
        let mut at = Some(id);
        // the bound protects against a loop of parents
        for _ in 0..64 {
            let Some((parent, own)) = at.and_then(|i| self.0.get(i)) else { return false };
            if *own {
                return true;
            }
            at = parent.as_deref();
        }
        false
    }
}

/// Every reminder of the workspace at `root`. An error means the folder cannot be read at all.
pub fn scan(root: &Path) -> io::Result<Vec<Pending>> {
    let pages_dir = root.join(crate::workspace::PAGES_DIR);
    fs::read_dir(&pages_dir)?;
    let mut holders = Holders::default();
    let mut files = Vec::new();
    markdown(&pages_dir, 64, &mut files);
    originals_first(&mut files);
    let mut pages = BTreeMap::new();
    for path in files {
        let Some(meta) = head(&path).and_then(|y| serde_yaml_ng::from_str::<PageMeta>(&y).ok()) else { continue };
        pages.entry(meta.id.clone()).or_insert(meta);
    }
    for (id, m) in &pages {
        holders.0.insert(id.clone(), (m.parent.clone(), m.locked || m.encrypted));
    }
    let mut databases = Vec::new();
    let folders = fs::read_dir(root.join(crate::workspace::DBS_DIR)).map(|d| d.flatten().collect::<Vec<_>>());
    for folder in folders.unwrap_or_default() {
        if !folder.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        let text = fs::read_to_string(folder.path().join("schema.json"));
        let Some(schema) = text.ok().and_then(|t| serde_json::from_str::<Schema>(&t).ok()) else { continue };
        holders.0.insert(schema.id.clone(), (schema.parent.clone(), schema.locked));
        databases.push((folder.path(), schema));
    }
    let mut found = Vec::new();
    for (id, m) in &pages {
        if m.reminder.is_empty() || m.trashed.is_some() {
            continue;
        }
        found.push(Pending {
            id: id.clone(),
            title: m.title.clone(),
            private: holders.private(id),
            when: m.reminder.clone(),
            repeat: String::new(),
            remind_day: 0,
        });
    }
    for (folder, schema) in databases {
        if schema.trashed.is_some() {
            continue;
        }
        let mut files = Vec::new();
        markdown(&folder.join("rows"), 0, &mut files);
        originals_first(&mut files);
        let mut seen = HashSet::new();
        for path in files {
            let Some(m) = head(&path).and_then(|y| serde_yaml_ng::from_str::<RowMeta>(&y).ok()) else { continue };
            if !seen.insert(m.id.clone()) || m.reminder.is_empty() || m.trashed.is_some() || m.archived {
                continue;
            }
            found.push(Pending {
                id: format!("{}/{}", schema.id, m.id),
                title: m.title,
                private: m.locked || holders.private(&schema.id),
                when: m.reminder,
                repeat: m.repeat,
                remind_day: m.remind_day,
            });
        }
    }
    found.sort_by(|a, b| (&a.when, &a.id).cmp(&(&b.when, &b.id)));
    Ok(found)
}

/// The latest time, not after `now`, at which `p` was to ring. A repeating card is not moved on
/// while the application is closed, so its later times are worked out here.
fn latest(p: &Pending, now: &str) -> Option<String> {
    let mut at = reminder::normalize(&p.when)?;
    if !reminder::is_due(&at, now) {
        return None;
    }
    let mut day = p.remind_day;
    // some ten years of a daily reminder
    for _ in 0..4000 {
        let Some(date) = at.get(..10).and_then(|d| d.parse::<Date>().ok()) else { break };
        match kanban::next_reminder(&at, &p.repeat, day, date) {
            Some((next, d)) if reminder::is_due(&next, now) => (at, day) = (next, d),
            _ => break,
        }
    }
    Some(at)
}

/// Days an entry is kept after its reminder was last seen in the files.
const KEPT_DAYS: i32 = 30;

/// What has been announced: key to the last day the reminder was seen.
pub struct Ledger {
    file: PathBuf,
}

impl Ledger {
    /// The ledger kept in the application's data folder `dir`.
    pub fn in_dir(dir: &Path) -> Ledger {
        Ledger { file: dir.join("reminders-sent.json") }
    }

    /// Read, change and write the ledger while holding its lock.
    fn update<R>(&self, change: impl FnOnce(&mut BTreeMap<String, String>) -> R) -> io::Result<R> {
        if let Some(dir) = self.file.parent() {
            fs::create_dir_all(dir)?;
        }
        let lock =
            fs::OpenOptions::new().create(true).truncate(false).write(true).open(self.file.with_extension("lock"))?;
        lock.lock()?;
        let mut sent: BTreeMap<String, String> =
            fs::read(&self.file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let before = sent.clone();
        let result = change(&mut sent);
        if sent != before {
            fsutil::atomic_write(&self.file, &serde_json::to_vec(&sent).map_err(io::Error::other)?)?;
        }
        Ok(result)
    }

    /// True for the one who asks first: they announce it.
    pub fn claim(&self, key: &str, today: Date) -> io::Result<bool> {
        self.update(|sent| sent.insert(key.to_string(), today.to_string()).is_none())
    }

    /// The reminders of `all` to announce now, each recorded before it is returned.
    pub fn take_due(&self, all: &[Pending], now: &str, today: Date) -> io::Result<Vec<Pending>> {
        self.update(|sent| {
            let day = today.to_string();
            let mut due = Vec::new();
            for p in all {
                let Some(at) = latest(p, now) else { continue };
                if sent.insert(key(&p.id, &at), day.clone()).is_none() {
                    due.push(p.clone());
                }
                // the time in the file is claimed too: it is what the application will find
                sent.insert(key(&p.id, &p.when), day.clone());
            }
            let limit = today.checked_sub(jiff::Span::new().days(KEPT_DAYS)).unwrap_or(today).to_string();
            sent.retain(|_, seen| *seen >= limit);
            due
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Workspace;

    fn date(s: &str) -> Date {
        s.parse().expect("a date")
    }

    fn pending(when: &str, repeat: &str) -> Pending {
        Pending {
            id: "a".into(),
            title: "Water the plants".into(),
            private: false,
            when: when.into(),
            repeat: repeat.into(),
            remind_day: 0,
        }
    }

    /// Every file of the workspace with its content.
    fn contents(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
        let mut out = BTreeMap::new();
        for e in fs::read_dir(dir).expect("folder").flatten() {
            if e.path().is_dir() {
                out.extend(contents(&e.path()));
            } else {
                out.insert(e.path(), fs::read(e.path()).expect("file"));
            }
        }
        out
    }

    #[test]
    fn the_files_are_read_and_left_untouched_and_protected_titles_are_marked() {
        let dir = tempfile::tempdir().expect("temp");
        let root = dir.path().join("w");
        let mut ws = Workspace::open_at(&root, dir.path().join("index.db")).expect("open");
        let open = ws.create_page(None, "Garden").expect("page");
        let closed = ws.create_page(None, "Safe").expect("page");
        let child = ws.create_page(Some(&closed), "Inside").expect("page");
        let trashed = ws.create_page(None, "Old").expect("page");
        for id in [&open, &child, &trashed] {
            ws.set_reminder(id, "2027-01-02 09:00").expect("reminder");
        }
        ws.page_mut(&closed).expect("page").meta.locked = true;
        ws.save_page(&closed).expect_err("a locked page is not saved the usual way");
        ws.write_page(&closed, false).expect("write");
        ws.page_mut(&trashed).expect("page").meta.trashed = Some("2027-01-01".into());
        ws.write_page(&trashed, false).expect("write");
        let db = ws.create_database(None, "Home").expect("database");
        let row = ws.add_row(&db, None, "Paint").expect("row");
        ws.set_row_reminder(&db, &row, "2027-01-03 08:00").expect("reminder");
        drop(ws);
        // a copy made by a sync tool does not ring a second time
        let copy = contents(&root).into_iter().find(|(p, _)| p.ends_with("pages/Garden.md")).expect("file").1;
        fs::write(root.join("pages/Garden 2.md"), copy).expect("copy");
        let before = contents(&root);
        let found = scan(&root).expect("scan");
        let seen: Vec<(&str, bool)> = found.iter().map(|p| (p.title.as_str(), p.private)).collect();
        assert_eq!(seen.len(), 3, "{seen:?}");
        assert!(seen.contains(&("Garden", false)) && seen.contains(&("Inside", true)));
        assert_eq!(seen[2], ("Paint", false));
        assert_eq!(found[2].id, format!("{db}/{row}"));
        assert_eq!(contents(&root), before);
        assert!(scan(&dir.path().join("missing")).is_err());
        assert!(!dir.path().join("missing").exists());
    }

    #[test]
    fn a_reminder_rings_once_whoever_asks() {
        let dir = tempfile::tempdir().expect("temp");
        let ledger = Ledger::in_dir(dir.path());
        let all = [pending("2027-01-02 09:00", "")];
        let today = date("2027-01-02");
        assert!(ledger.take_due(&all, "2027-01-02 08:59", today).expect("ledger").is_empty());
        assert_eq!(ledger.take_due(&all, "2027-01-02 09:00", today).expect("ledger").len(), 1);
        assert!(ledger.take_due(&all, "2027-01-02 09:01", today).expect("ledger").is_empty());
        assert!(!ledger.claim(&key("a", "2027-01-02 09:00"), today).expect("ledger"), "the application stays silent");
        assert!(ledger.claim(&key("b", "2027-01-02 09:00"), today).expect("ledger"));
        assert!(!ledger.claim(&key("b", "2027-01-02 09:00"), today).expect("ledger"));
        // kept as long as the reminder stays in the files, however long that is
        assert!(ledger.take_due(&all, "2027-03-01 09:00", date("2027-01-20")).expect("ledger").is_empty());
        assert!(ledger.take_due(&all, "2027-03-01 09:00", date("2027-02-15")).expect("ledger").is_empty());
        assert!(ledger.claim(&key("b", "2027-01-02 09:00"), date("2027-02-15")).expect("ledger"), "gone is forgotten");
    }

    #[test]
    fn a_repeating_card_rings_each_time_while_the_application_is_closed() {
        let dir = tempfile::tempdir().expect("temp");
        let ledger = Ledger::in_dir(dir.path());
        let all = [pending("2027-01-04 09:00", "daily")];
        let ring = |now: &str| ledger.take_due(&all, now, date(&now[..10])).expect("ledger").len();
        assert_eq!(ring("2027-01-04 09:00"), 1);
        assert_eq!(ring("2027-01-04 23:00"), 0);
        assert_eq!(ring("2027-01-05 09:00"), 1);
        assert_eq!(ring("2027-01-08 10:00"), 1, "one for the days missed");
        assert_eq!(latest(&all[0], "2027-01-08 10:00").as_deref(), Some("2027-01-08 09:00"));
    }
}
