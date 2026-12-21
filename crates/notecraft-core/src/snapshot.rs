//! Snapshots: copies of files taken just before something destructive, kept outside the notes.
//!
//! A snapshot lives in `<index folder>/snapshots/<id>/` (next to the search index, never in the
//! notes folder, so a sync tool or an assistant that only reaches the notes cannot touch it):
//! a `manifest.json` and a `files/` tree that mirrors the workspace layout.
//!
//! They are taken automatically before deleting for good, emptying the trash, deleting a database
//! property and by the MCP server before it replaces a page body. Restoring writes the files back
//! (after taking a snapshot of what is there now, so a restore can itself be undone).

use crate::workspace::{DocId, Workspace};
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

/// Snapshots kept per workspace; the oldest are removed first.
pub const KEEP: usize = 200;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SnapshotInfo {
    pub id: String,
    pub time: String,
    pub reason: String,
    /// Titles of the documents covered, for display.
    pub items: Vec<String>,
    /// Workspace-relative paths of the files copied.
    pub files: Vec<String>,
}

fn collect_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            collect_files(&p, out);
        } else if p.is_file() {
            out.push(p);
        }
    }
}

/// Copy `files` (under `root`) into a new snapshot below `base`. `None` when none of them exists.
pub fn write_snapshot(
    root: &Path,
    base: &Path,
    files: &[PathBuf],
    items: Vec<String>,
    reason: &str,
) -> Result<Option<SnapshotInfo>> {
    let files: Vec<&PathBuf> = files.iter().filter(|f| f.is_file()).collect();
    if files.is_empty() {
        return Ok(None);
    }
    let stamp: String = crate::now_string().chars().filter(|c| c.is_ascii_digit() || *c == 'T').collect();
    let mut id = stamp.clone();
    let mut n = 1;
    while base.join(&id).exists() {
        id = format!("{stamp}-{n}");
        n += 1;
    }
    let dir = base.join(&id);
    let mut rels = Vec::new();
    for f in files {
        let Ok(rel) = f.strip_prefix(root) else { continue };
        let target = dir.join("files").join(rel);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::copy(f, &target)?;
        rels.push(crate::fsutil::rel_string(root, f));
    }
    let info = SnapshotInfo { id, time: crate::now_string(), reason: reason.to_string(), items, files: rels };
    fs::write(dir.join("manifest.json"), serde_json::to_vec_pretty(&info)?)?;
    Ok(Some(info))
}

/// All snapshots below `base`, newest first.
pub fn list_snapshots_in(base: &Path) -> Vec<SnapshotInfo> {
    let mut out: Vec<SnapshotInfo> = fs::read_dir(base)
        .map(|rd| {
            rd.flatten()
                .filter_map(|e| fs::read(e.path().join("manifest.json")).ok())
                .filter_map(|b| serde_json::from_slice(&b).ok())
                .collect()
        })
        .unwrap_or_default();
    out.sort_by(|a, b| b.id.cmp(&a.id));
    out
}

impl Workspace {
    /// Where this workspace's snapshots are kept.
    pub fn snapshot_dir(&self) -> PathBuf {
        self.index_file.parent().map(|p| p.join("snapshots")).unwrap_or_else(|| PathBuf::from("snapshots"))
    }

    fn files_of(&self, doc: &DocId) -> Vec<PathBuf> {
        let mut out = Vec::new();
        match doc {
            DocId::Page(id) => out.extend(self.pages.get(id).and_then(|p| p.path.clone())),
            DocId::Row(db, r) => out.extend(self.dbs.get(db).and_then(|d| d.rows.get(r)).and_then(|r| r.path.clone())),
            DocId::Database(id) => {
                if let Some(d) = self.dbs.get(id) {
                    collect_files(&d.dir, &mut out);
                }
            }
        }
        out
    }

    /// Copy the files of these documents (and what is inside them) before a destructive change.
    /// Returns the snapshot id, or `None` when there was nothing on disk to copy.
    pub fn snapshot_docs(&self, docs: &[DocId], reason: &str) -> Result<Option<String>> {
        let mut all: Vec<DocId> = Vec::new();
        for d in docs {
            if !all.contains(d) {
                all.push(d.clone());
            }
            for x in self.descendants(d) {
                if !all.contains(&x) {
                    all.push(x);
                }
            }
        }
        let mut files: Vec<PathBuf> = all.iter().flat_map(|d| self.files_of(d)).collect();
        files.sort();
        files.dedup();
        let titles: Vec<String> = docs.iter().map(|d| self.title(d)).collect();
        self.snapshot_files(&files, titles, reason)
    }

    fn snapshot_files(&self, files: &[PathBuf], items: Vec<String>, reason: &str) -> Result<Option<String>> {
        let made = write_snapshot(&self.root, &self.snapshot_dir(), files, items, reason)?;
        if made.is_some() {
            self.prune_snapshots(KEEP);
        }
        Ok(made.map(|i| i.id))
    }

    /// Where a file of a snapshot goes back to, refused unless it stays inside the workspace.
    /// The manifest is a plain file next to the index: whatever it says, nothing is written
    /// through an absolute path, a `..`, or a symbolic link (or junction) leading out.
    fn checked_target(&self, dir: &Path, rel: &str) -> Result<(PathBuf, PathBuf)> {
        let refuse = || Error::Invalid(format!("snapshot file outside the workspace: {rel}"));
        let rel_path = plain_relative(rel).ok_or_else(refuse)?;
        let files = dir.join("files");
        // the saved copy itself is read only from inside the snapshot, never through a link
        if leads_out(&files, &rel_path) {
            return Err(refuse());
        }
        let source = files.join(&rel_path);
        let target = self.restore_target(&source, &rel.replace('\\', "/"));
        let inside = target.strip_prefix(&self.root).map_err(|_| refuse())?;
        if plain_relative(&inside.to_string_lossy()).is_none() || leads_out(&self.root, inside) {
            return Err(refuse());
        }
        Ok((source, target))
    }

    /// Where a saved file goes back to. A page may have been renamed or moved since:
    /// its version then replaces the file it lives in now. A name taken by another
    /// page is never overwritten.
    fn restore_target(&self, source: &Path, rel: &str) -> PathBuf {
        let target = self.root.join(rel);
        if !rel.starts_with(crate::workspace::PAGES_DIR) || !rel.ends_with(".md") {
            return target;
        }
        let Some(id) = crate::backup::id_in_file(source) else { return target };
        if let Some(path) = self.pages.get(&id).and_then(|p| p.path.clone()) {
            return path;
        }
        if target.exists() && crate::backup::id_in_file(&target).as_ref() != Some(&id) {
            let stem = target.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
            let parent = target.parent().unwrap_or(&self.root).to_path_buf();
            return crate::fsutil::unique_path(&parent, &format!("{stem} (restored)"), ".md");
        }
        target
    }

    fn restore_file(&self, source: &Path, target: &Path) -> Result<()> {
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        let document = target.extension().is_some_and(|e| e == "md")
            && [crate::workspace::PAGES_DIR, crate::workspace::DBS_DIR]
                .iter()
                .any(|d| target.starts_with(self.root.join(d)));
        if document {
            // the version may date from a time when the file was at another depth
            self.write_text(target, &crate::layout::from_disk(&fs::read_to_string(source)?))
        } else {
            fs::copy(source, target)?;
            Ok(())
        }
    }

    /// Path of the file behind a document, relative to the workspace root.
    pub fn doc_relative_path(&self, doc: &DocId) -> Option<String> {
        let p = self.files_of(doc).into_iter().next()?;
        Some(p.strip_prefix(&self.root).ok()?.to_string_lossy().to_string())
    }

    /// Put back one file of a snapshot (a single page version). What is there now is snapshotted first.
    pub fn restore_snapshot_file(&mut self, id: &str, rel: &str) -> Result<()> {
        let dir = self.snapshot_dir().join(checked_id(id)?);
        let (source, target) = self.checked_target(&dir, rel)?;
        if !is_plain_file(&source) {
            return Err(Error::NotFound(format!("{id}/{rel}")));
        }
        let name = target.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        self.snapshot_files(std::slice::from_ref(&target), vec![name], &format!("before restoring {id}"))?;
        self.restore_file(&source, &target)?;
        self.reload()
    }

    /// All snapshots, newest first.
    pub fn list_snapshots(&self) -> Vec<SnapshotInfo> {
        list_snapshots_in(&self.snapshot_dir())
    }

    /// Remove the oldest snapshots beyond `keep`.
    pub fn prune_snapshots(&self, keep: usize) {
        let manual = self.list_snapshots().into_iter().filter(|i| i.reason != crate::backup::AUTO_REASON);
        for old in manual.skip(keep) {
            let _ = fs::remove_dir_all(self.snapshot_dir().join(old.id));
        }
    }

    /// Put the files of a snapshot back. What is overwritten is snapshotted first.
    /// Returns the number of files restored.
    pub fn restore_snapshot(&mut self, id: &str) -> Result<usize> {
        let dir = self.snapshot_dir().join(checked_id(id)?);
        let bytes = fs::read(dir.join("manifest.json")).map_err(|_| Error::NotFound(format!("snapshot {id}")))?;
        let info: SnapshotInfo = serde_json::from_slice(&bytes)?;
        // every path is checked before anything is written: one bad entry refuses the whole restore
        let pairs: Vec<(PathBuf, PathBuf)> =
            info.files.iter().map(|r| self.checked_target(&dir, r)).collect::<Result<_>>()?;
        let targets: Vec<PathBuf> = pairs.iter().map(|(_, t)| t.clone()).collect();
        self.snapshot_files(&targets, info.items.clone(), &format!("before restoring {id}"))?;
        for (source, target) in &pairs {
            self.restore_file(source, target)?;
        }
        self.reload()?;
        Ok(pairs.len())
    }
}

/// A snapshot id names one folder below the snapshot folder, nothing else (no separator of any
/// platform, no `..`, no drive or root).
fn checked_id(id: &str) -> Result<&str> {
    let one_name =
        matches!(Path::new(id).components().collect::<Vec<_>>().as_slice(), [std::path::Component::Normal(_)]);
    if !one_name || id.contains(['/', '\\', ':']) {
        return Err(Error::Invalid("bad snapshot id".into()));
    }
    Ok(id)
}

/// `rel` as a path below a root: only plain names (and `.`), never absolute, `..`, a drive or a
/// Windows prefix. Backslashes count as separators on every platform, so a manifest written on
/// one system is judged the same on another. On Windows a `:` (drive, alternate data stream) is
/// refused too; elsewhere it is an ordinary character of a file name.
fn plain_relative(rel: &str) -> Option<PathBuf> {
    use std::path::Component;
    let rel = rel.replace('\\', "/");
    let path = Path::new(&rel);
    let plain = !rel.is_empty()
        && !rel.starts_with('/')
        && !path.has_root()
        && path.components().all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
        && !(cfg!(windows) && rel.contains(':'));
    plain.then(|| path.to_path_buf())
}

/// Whether some part of `root/inside` that already exists is a symbolic link (or a Windows
/// junction): writing there could land outside the workspace.
fn leads_out(root: &Path, inside: &Path) -> bool {
    let mut at = root.to_path_buf();
    for c in inside.components() {
        at.push(c);
        match fs::symlink_metadata(&at) {
            Ok(m) if m.file_type().is_symlink() => return true,
            Ok(_) => {}
            Err(_) => return false, // nothing further exists yet
        }
    }
    false
}

/// A regular file, not a link to one.
fn is_plain_file(p: &Path) -> bool {
    fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_file())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blocks::{Block, BlockKind};

    fn ws() -> (tempfile::TempDir, Workspace) {
        let dir = tempfile::tempdir().unwrap();
        let index = dir.path().join("idx").join("index.db");
        let w = Workspace::open_at(dir.path().join("notes"), index).unwrap();
        (dir, w)
    }

    #[test]
    fn one_page_version_can_be_restored() {
        let (_d, mut w) = ws();
        let doc = page(&mut w, "Doc", "first");
        let rel = w.doc_relative_path(&doc).expect("path");
        let id = w.snapshot_docs(std::slice::from_ref(&doc), "test").unwrap().expect("snapshot");
        w.blocks_mut(&doc).unwrap()[0].text = "second".into();
        w.save(&doc).unwrap();
        w.restore_snapshot_file(&id, &rel).unwrap();
        assert_eq!(w.blocks(&doc).unwrap()[0].text, "first");
        assert!(w.restore_snapshot_file(&id, "../x.md").is_err());
    }

    fn page(w: &mut Workspace, title: &str, text: &str) -> DocId {
        let id = w.create_page(None, title).unwrap();
        let doc = DocId::Page(id);
        w.blocks_mut(&doc).unwrap().push(Block::new(BlockKind::Paragraph, text));
        w.save(&doc).unwrap();
        doc
    }

    #[test]
    fn deleting_for_good_keeps_a_copy_that_can_be_restored() {
        let (d, mut w) = ws();
        let doc = page(&mut w, "Precious", "do not lose me");
        w.trash_doc(&doc).unwrap();
        w.delete_forever(&doc).unwrap();
        assert!(w.pages.is_empty());

        let snaps = w.list_snapshots();
        assert_eq!(snaps.len(), 1);
        assert_eq!(snaps[0].reason, "delete forever");
        assert_eq!(snaps[0].items, vec!["Precious".to_string()]);
        // the copy lives outside the notes folder
        assert!(w.snapshot_dir().starts_with(d.path().join("idx")));
        assert!(!w.snapshot_dir().starts_with(&w.root));

        assert_eq!(w.restore_snapshot(&snaps[0].id).unwrap(), 1);
        let back = w.pages.values().next().unwrap();
        assert_eq!(back.meta.title, "Precious");
        assert!(back.blocks.iter().any(|b| b.text == "do not lose me"));
    }

    #[test]
    fn emptying_the_trash_takes_one_snapshot_of_everything_in_it() {
        let (_d, mut w) = ws();
        let a = page(&mut w, "A", "one");
        let b = page(&mut w, "B", "two");
        let keep = page(&mut w, "Keep", "three");
        w.trash_doc(&a).unwrap();
        w.trash_doc(&b).unwrap();
        w.empty_trash().unwrap();
        assert_eq!(w.pages.len(), 1);
        assert!(w.pages.contains_key(keep.id()));
        let snaps = w.list_snapshots();
        assert_eq!(snaps.len(), 1);
        assert_eq!(snaps[0].reason, "empty trash");
        assert_eq!(snaps[0].files.len(), 2);
        w.restore_snapshot(&snaps[0].id).unwrap();
        assert_eq!(w.pages.len(), 3);
    }

    #[test]
    fn restoring_is_itself_undoable_and_pruning_keeps_the_newest() {
        let (_d, mut w) = ws();
        let doc = page(&mut w, "Draft", "v1");
        let first = w.snapshot_docs(std::slice::from_ref(&doc), "manual").unwrap().unwrap();
        w.blocks_mut(&doc).unwrap()[0].text = "v2".into();
        w.save(&doc).unwrap();
        w.restore_snapshot(&first).unwrap();
        assert_eq!(w.blocks(&doc).unwrap()[0].text, "v1");
        let snaps = w.list_snapshots();
        assert_eq!(snaps.len(), 2, "the restore took a snapshot of v2 first");
        assert!(snaps[0].reason.starts_with("before restoring"));
        w.prune_snapshots(1);
        assert_eq!(w.list_snapshots().len(), 1);
        assert!(w.restore_snapshot("../etc").is_err());
    }

    /// A snapshot written by hand, as a tampered manifest would be: `(path in the manifest, content)`.
    fn forged(w: &Workspace, id: &str, files: &[(&str, &str)]) {
        let dir = w.snapshot_dir().join(id);
        for (rel, text) in files {
            if let Some(rel) = plain_relative(rel) {
                let p = dir.join("files").join(rel);
                fs::create_dir_all(p.parent().unwrap()).unwrap();
                fs::write(p, text).unwrap();
            }
        }
        let info = SnapshotInfo {
            id: id.into(),
            time: "2026-12-21".into(),
            reason: "forged".into(),
            items: vec![],
            files: files.iter().map(|(r, _)| r.to_string()).collect(),
        };
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("manifest.json"), serde_json::to_vec(&info).unwrap()).unwrap();
    }

    fn refused(r: Result<usize>) -> bool {
        matches!(r, Err(Error::Invalid(ref m)) if m.contains("outside the workspace"))
    }

    #[test]
    fn an_absolute_path_in_the_manifest_is_refused_before_any_write() {
        let (_d, mut w) = ws();
        let outside = tempfile::tempdir().unwrap();
        let victim = outside.path().join("victim.txt");
        fs::write(&victim, "untouched").unwrap();
        let abs = victim.to_string_lossy().to_string();
        forged(&w, "20261221T000000", &[("assets/ok.txt", "fine"), (&abs, "overwritten")]);
        let before = w.list_snapshots().len();
        assert!(refused(w.restore_snapshot("20261221T000000")));
        assert_eq!(fs::read_to_string(&victim).unwrap(), "untouched");
        assert!(!w.root.join("assets/ok.txt").exists(), "nothing restored when one entry is bad");
        assert_eq!(w.list_snapshots().len(), before, "no 'before restoring' snapshot either");
        assert!(w.restore_snapshot_file("20261221T000000", &abs).is_err());
        assert_eq!(fs::read_to_string(&victim).unwrap(), "untouched");
    }

    #[test]
    fn dot_dot_and_windows_style_paths_are_refused_before_any_write() {
        let (_d, mut w) = ws();
        let mut bads = vec!["../escaped.txt", "assets/../../escaped.txt", "..\\escaped.txt", "\\escaped.txt"];
        if cfg!(windows) {
            // a drive or an alternate data stream only means something on Windows
            bads.extend(["C:\\escaped.txt", "C:escaped.txt", "assets/ok.txt:stream"]);
        }
        for (n, bad) in bads.into_iter().enumerate() {
            let id = format!("20261221T00000{n}");
            forged(&w, &id, &[("assets/ok.txt", "fine"), (bad, "escaped")]);
            assert!(refused(w.restore_snapshot(&id)), "{bad}");
            assert!(!w.root.join("assets/ok.txt").exists(), "{bad}: nothing restored");
            assert!(!w.root.parent().unwrap().join("escaped.txt").exists(), "{bad}");
        }
        assert!(w.list_snapshots().iter().all(|s| s.reason == "forged"));
        // ids name one folder below the snapshot folder, on every platform
        for id in ["..\\idx", "a\\..\\..", "C:x", "/tmp", ""] {
            assert!(matches!(w.restore_snapshot(id), Err(Error::Invalid(_))), "{id:?}");
        }
    }

    #[test]
    fn a_normal_snapshot_still_restores_its_attachment() {
        let (_d, mut w) = ws();
        forged(&w, "20261221T000000", &[("assets/ok.txt", "fine"), ("./assets/b.txt", "also")]);
        assert_eq!(w.restore_snapshot("20261221T000000").unwrap(), 2);
        assert_eq!(fs::read_to_string(w.root.join("assets/ok.txt")).unwrap(), "fine");
        assert_eq!(fs::read_to_string(w.root.join("assets/b.txt")).unwrap(), "also");
    }

    #[test]
    #[cfg(unix)]
    fn a_symbolic_link_leading_out_is_refused_before_any_write() {
        let (_d, mut w) = ws();
        let outside = tempfile::tempdir().unwrap();
        fs::create_dir_all(w.root.join("assets")).unwrap();
        std::os::unix::fs::symlink(outside.path(), w.root.join("assets/out")).unwrap();
        forged(&w, "20261221T000000", &[("assets/ok.txt", "fine"), ("assets/out/evil.txt", "escaped")]);
        assert!(refused(w.restore_snapshot("20261221T000000")));
        assert!(!outside.path().join("evil.txt").exists());
        assert!(!w.root.join("assets/ok.txt").exists());
        assert!(w.restore_snapshot_file("20261221T000000", "assets/out/evil.txt").is_err());
        assert!(!outside.path().join("evil.txt").exists());

        // a link at the file itself, and a saved copy that is a link to a file elsewhere
        let secret = outside.path().join("secret.txt");
        fs::write(&secret, "secret").unwrap();
        std::os::unix::fs::symlink(&secret, w.root.join("assets/link.txt")).unwrap();
        forged(&w, "20261221T000001", &[("assets/link.txt", "overwritten")]);
        assert!(refused(w.restore_snapshot("20261221T000001")));
        assert_eq!(fs::read_to_string(&secret).unwrap(), "secret");
        let files = w.snapshot_dir().join("20261221T000002/files/assets");
        forged(&w, "20261221T000002", &[]);
        fs::create_dir_all(&files).unwrap();
        std::os::unix::fs::symlink(&secret, files.join("copied.txt")).unwrap();
        let manifest = w.snapshot_dir().join("20261221T000002/manifest.json");
        let mut info: SnapshotInfo = serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
        info.files = vec!["assets/copied.txt".into()];
        fs::write(&manifest, serde_json::to_vec(&info).unwrap()).unwrap();
        assert!(refused(w.restore_snapshot("20261221T000002")));
        assert!(!w.root.join("assets/copied.txt").exists(), "the secret is not copied into the notes");
    }

    #[test]
    fn deleting_a_property_snapshots_the_database() {
        let (_d, mut w) = ws();
        let db = w.create_database(None, "Tasks").unwrap();
        let row = w.add_row(&db, None, "Write").unwrap();
        let prop = w.dbs[&db].schema.properties.iter().find(|p| p.name == "Status").unwrap().id.clone();
        w.dbs.get_mut(&db).unwrap().rows.get_mut(&row).unwrap().meta.properties.insert("Status".into(), "Done".into());
        w.save_row(&db, &row).unwrap();
        w.delete_property(&db, &prop).unwrap();
        let snaps = w.list_snapshots();
        assert_eq!(snaps.len(), 1);
        assert_eq!(snaps[0].reason, "delete property");
        w.restore_snapshot(&snaps[0].id).unwrap();
        assert!(w.dbs[&db].schema.properties.iter().any(|p| p.name == "Status"));
    }
}
