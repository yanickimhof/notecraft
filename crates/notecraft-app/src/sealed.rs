//! Encrypted attachments on screen: the pictures of an open encrypted page are decrypted in
//! memory only; opening a file needs a temporary plain copy, removed when the vault locks and
//! when the app quits.

use eframe::egui;
use notecraft_core::vault::FILE_SUFFIX;
use notecraft_core::workspace::Workspace;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Clone)]
struct Sealed {
    name: String,
    bytes: Arc<[u8]>,
    dims: Option<(u32, u32)>,
}

thread_local! {
    /// What was decrypted for the pages shown so far (the interface runs on one thread).
    static OPENED: RefCell<HashMap<String, Sealed>> = RefCell::new(HashMap::new());
    /// What could not be opened: not tried again at every frame.
    static FAILED: RefCell<HashSet<String>> = RefCell::new(HashSet::new());
}

pub fn is_sealed(rel: &str) -> bool {
    rel.ends_with(FILE_SUFFIX)
}

/// Decrypt the files a page links to, so that the editor can draw them.
pub fn prime<'a>(ws: &Workspace, paths: impl Iterator<Item = &'a str>) {
    OPENED.with_borrow_mut(|cache| {
        for rel in paths.filter(|p| is_sealed(p)) {
            if cache.contains_key(rel) || FAILED.with_borrow(|f| f.contains(rel)) {
                continue;
            }
            if let Ok((name, bytes)) = ws.read_sealed_asset(rel) {
                let dims = image::ImageReader::new(std::io::Cursor::new(&bytes))
                    .with_guessed_format()
                    .ok()
                    .and_then(|r| r.into_dimensions().ok())
                    .filter(|(w, h)| *w > 0 && *h > 0);
                cache.insert(rel.to_string(), Sealed { name, bytes: bytes.into(), dims });
            } else if ws.vault_is_open() {
                // (while locked, as for a cover on a locked page, it is simply not possible yet)
                FAILED.with_borrow_mut(|f| f.insert(rel.to_string()));
            }
        }
    });
}

fn uri(rel: &str) -> String {
    format!("bytes://sealed/{}", rel.strip_suffix(FILE_SUFFIX).unwrap_or(rel))
}

/// The picture at `rel` and its size, whether the file is plain or encrypted. `None` when the
/// file is missing or still locked.
pub fn picture(root: &Path, rel: &str) -> Option<(egui::Image<'static>, Option<(u32, u32)>)> {
    if is_sealed(rel) {
        let found = OPENED.with_borrow(|c| c.get(rel).cloned())?;
        return Some((egui::Image::from_bytes(uri(rel), found.bytes), found.dims));
    }
    let abs = root.join(rel);
    abs.is_file().then(|| (egui::Image::new(format!("file://{}", abs.display())), crate::editor::image_dims(&abs)))
}

/// Name and size of an encrypted file that has been decrypted for display.
pub fn about(rel: &str) -> Option<(String, u64)> {
    OPENED.with_borrow(|c| c.get(rel).map(|s| (s.name.clone(), s.bytes.len() as u64)))
}

/// Forget every decrypted byte (the vault is locking).
pub fn forget(ctx: &egui::Context) {
    FAILED.with_borrow_mut(HashSet::clear);
    OPENED.with_borrow_mut(|c| {
        for rel in c.keys() {
            ctx.forget_image(&uri(rel));
        }
        c.clear();
    });
}

/// Temporary plain copies made to open an encrypted file with another application.
///
/// A copy is only ever deleted when it holds exactly what the encrypted file holds. One that was
/// changed and could not be encrypted again, or whose folder received another file ("Save as",
/// the lock file of an application still editing), is kept and in the end moved aside.
#[derive(Default)]
pub struct OpenCopies {
    dir: Option<PathBuf>,
    files: Vec<OpenCopy>,
}

/// One plain copy, and what both sides held when they were last in step.
struct OpenCopy {
    root: PathBuf,
    rel: String,
    path: PathBuf,
    stamp: Stamp,
    /// Content of the plain copy.
    hash: u64,
    /// Content of the encrypted file.
    sealed: u64,
    edited: bool,
}

type Stamp = Option<(std::time::SystemTime, u64)>;

/// The note left beside each copy, so that the next launch knows whether it may be deleted.
const MARKER: &str = ".notecraft-copy";
const PREFIX: &str = "notecraft-open-";

fn stamp(path: &Path) -> Stamp {
    let m = std::fs::metadata(path).ok()?;
    Some((m.modified().ok()?, m.len()))
}

/// The same from one run to the next of one build, which is all the marker needs: a marker
/// that does not match only means the copy is kept.
fn digest(bytes: &[u8]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    bytes.hash(&mut h);
    h.finish()
}

fn file_digest(path: &Path) -> Option<u64> {
    std::fs::read(path).ok().map(|b| digest(&b))
}

fn mark(copy: &Path, hash: u64, root: &Path) {
    let (Some(own), Some(name)) = (copy.parent(), copy.file_name()) else { return };
    let text = format!("{hash}\n{}\n{}", name.to_string_lossy(), root.display());
    let _ = std::fs::write(own.join(MARKER), text);
}

/// Whether the folder of a copy holds that copy, unchanged, and nothing else.
fn untouched(copy: &Path, hash: u64) -> bool {
    let Some(own) = copy.parent() else { return false };
    let Ok(rd) = std::fs::read_dir(own) else { return false };
    let alone = rd.flatten().all(|e| e.path() == copy || e.file_name() == MARKER || e.file_name() == ".DS_Store");
    alone && file_digest(copy).map_or(!copy.exists(), |d| d == hash)
}

/// Where copies that hold unencrypted work are put aside: with the data the app keeps for this
/// workspace on this computer, never inside the workspace (which may be synced).
pub fn recovery_dir(root: &Path) -> PathBuf {
    let index = notecraft_core::sync::index_file_for(root);
    index.parent().unwrap_or(&index).join("recovered")
}

fn put_aside(own: &Path, root: &Path) -> Option<PathBuf> {
    let base = recovery_dir(root);
    private_dir(&base).ok()?;
    let target = base.join(notecraft_core::ids::new_id());
    std::fs::rename(own, &target).ok()?;
    let _ = std::fs::remove_file(target.join(MARKER));
    Some(target)
}

impl OpenCopies {
    /// Write a plain copy of `rel` in a folder only this user can read; returns its path.
    pub fn write(&mut self, ws: &Workspace, rel: &str) -> notecraft_core::Result<PathBuf> {
        let sealed = file_digest(&ws.root.join(rel)).unwrap_or_default();
        // asked again while the first copy is there: the same one, never a second to diverge
        let open = self.files.iter().find(|f| f.root == ws.root && f.rel == rel && f.path.exists());
        if let Some(f) = open {
            if f.sealed == sealed || !untouched(&f.path, f.hash) {
                return Ok(f.path.clone());
            }
        }
        let (name, bytes) = ws.read_sealed_asset(rel)?;
        let dir = match &self.dir {
            Some(d) if d.exists() => d.clone(),
            _ => {
                let d = std::env::temp_dir().join(format!("{PREFIX}{}", notecraft_core::ids::new_id()));
                private_dir(&d)?;
                self.dir = Some(d.clone());
                d
            }
        };
        // each file in its own folder: two files of the same name never replace each other
        let own = dir.join(notecraft_core::ids::new_id());
        private_dir(&own)?;
        let name = Path::new(&name).file_name().map(PathBuf::from).unwrap_or_else(|| "file".into());
        let path = own.join(name);
        std::fs::write(&path, &bytes)?;
        let hash = digest(&bytes);
        mark(&path, hash, &ws.root);
        self.files.retain(|f| !(f.root == ws.root && f.rel == rel && !f.path.exists()));
        self.files.push(OpenCopy {
            root: ws.root.clone(),
            rel: rel.to_string(),
            path: path.clone(),
            stamp: stamp(&path),
            hash,
            sealed,
            edited: false,
        });
        Ok(path)
    }

    /// Encrypt again the copies that another application has changed. Returns the files written
    /// and, for those that could not be, the error.
    pub fn save_back(&mut self, ws: &mut Workspace) -> (Vec<String>, Vec<String>) {
        let (mut saved, mut failed) = (Vec::new(), Vec::new());
        // locked: tried again once the passphrase is known
        if !ws.vault_is_open() {
            return (saved, failed);
        }
        let root = ws.root.clone();
        for f in self.files.iter_mut().filter(|f| f.root == root) {
            let now = stamp(&f.path);
            if now.is_none() || now == f.stamp {
                continue;
            }
            let Ok(bytes) = std::fs::read(&f.path) else { continue };
            let hash = digest(&bytes);
            if hash != f.hash {
                // reported once; tried again when the file is saved again
                f.stamp = now;
                if file_digest(&root.join(&f.rel)) != Some(f.sealed) {
                    failed.push("the encrypted file also changed: your copy is kept".to_string());
                    continue;
                }
                if let Err(e) = ws.reseal_asset(&f.rel, &bytes) {
                    failed.push(e.to_string());
                    continue;
                }
                f.hash = hash;
                f.sealed = file_digest(&root.join(&f.rel)).unwrap_or_default();
                f.edited = true;
                mark(&f.path, hash, &root);
                saved.push(f.rel.clone());
            }
            f.stamp = now;
        }
        (saved, failed)
    }

    /// Delete the plain copies. While the app goes on (`leaving` false), a copy somebody worked on
    /// stays and is still watched, as its application may well have it open. When it quits, what
    /// is not encrypted is moved aside. Returns where unencrypted work now is.
    pub fn clear(&mut self, leaving: bool) -> Vec<PathBuf> {
        let mut unsaved = Vec::new();
        self.files.retain(|f| {
            let Some(own) = f.path.parent() else { return false };
            if untouched(&f.path, f.hash) {
                if leaving || !f.edited {
                    let _ = std::fs::remove_dir_all(own);
                    return false;
                }
                return true;
            }
            if leaving {
                unsaved.push(put_aside(own, &f.root).unwrap_or_else(|| own.to_path_buf()));
                return false;
            }
            unsaved.push(f.path.clone());
            true
        });
        if self.files.is_empty() {
            if let Some(dir) = self.dir.take() {
                // only when empty: nothing is ever swept away with it
                let _ = std::fs::remove_dir(dir);
            }
        }
        unsaved
    }

    /// Copies left by a session that did not end normally: the unchanged ones are deleted, the
    /// others moved aside.
    pub fn remove_stale() {
        let Ok(rd) = std::fs::read_dir(std::env::temp_dir()) else { return };
        for e in rd.flatten().filter(|e| e.file_name().to_string_lossy().starts_with(PREFIX)) {
            sweep(&e.path());
        }
    }
}

fn sweep(dir: &Path) {
    let Ok(owns) = std::fs::read_dir(dir) else { return };
    for own in owns.flatten().map(|e| e.path()) {
        let Ok(text) = std::fs::read_to_string(own.join(MARKER)) else { continue };
        let mut lines = text.splitn(3, '\n');
        let (Some(hash), Some(name), Some(root)) = (lines.next(), lines.next(), lines.next()) else { continue };
        let Ok(hash) = hash.parse::<u64>() else { continue };
        if untouched(&own.join(name), hash) {
            let _ = std::fs::remove_dir_all(&own);
        } else {
            let _ = put_aside(&own, Path::new(root));
        }
    }
    let _ = std::fs::remove_dir(dir);
}

impl Drop for OpenCopies {
    fn drop(&mut self) {
        let _ = self.clear(true);
    }
}

fn private_dir(path: &Path) -> std::io::Result<()> {
    let mut b = std::fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut b, 0o700);
    b.create(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use notecraft_core::blocks;

    #[test]
    fn an_encrypted_file_is_shown_opened_and_cleaned_up() {
        let dir = tempfile::tempdir().unwrap();
        let mut w = Workspace::open_at(dir.path().join("ws"), dir.path().join("i.db")).unwrap();
        let rel = w.add_asset_bytes("report.pdf", b"CONTENT").unwrap();
        let id = w.create_page(None, "P").unwrap();
        w.pages.get_mut(&id).unwrap().blocks = blocks::from_markdown(&format!("[📎 r]({rel})\n"));
        w.save_page(&id).unwrap();
        w.encrypt_page(&id, "a long enough phrase").unwrap();
        let sealed = w.page_attachments(&id).remove(0);
        prime(&w, std::iter::once(sealed.as_str()));
        assert_eq!(about(&sealed), Some(("report.pdf".to_string(), 7)));
        assert!(picture(&w.root, &sealed).is_some());

        // asked while locked (the cover of a locked page), shown once unlocked
        forget(&egui::Context::default());
        w.lock_vault();
        prime(&w, std::iter::once(sealed.as_str()));
        w.unlock_page(&id, "a long enough phrase").unwrap();
        prime(&w, std::iter::once(sealed.as_str()));
        assert!(picture(&w.root, &sealed).is_some());

        let mut copies = OpenCopies::default();
        let copy = copies.write(&w, &sealed).unwrap();
        assert_eq!(std::fs::read(&copy).unwrap(), b"CONTENT");
        assert_eq!(copy.file_name().unwrap(), "report.pdf");
        assert!(copies.clear(false).is_empty());
        assert!(!copy.exists(), "the plain copy is gone");

        forget(&egui::Context::default());
        w.lock_vault();
        assert!(picture(&w.root, &sealed).is_none() && about(&sealed).is_none());
    }
}

#[cfg(test)]
mod edited_copy_tests {
    use super::*;

    const PASS: &str = "correct horse battery staple";

    /// A workspace with an encrypted page linking one encrypted file.
    fn sealed_file() -> (tempfile::TempDir, Workspace, String) {
        let dir = tempfile::tempdir().unwrap();
        let mut ws = Workspace::open(dir.path()).unwrap();
        let id = ws.create_page(None, "A").unwrap();
        let rel = ws.add_asset_bytes("lettre.docx", b"version one").unwrap();
        ws.pages.get_mut(&id).unwrap().blocks = notecraft_core::blocks::from_markdown(&format!("[x]({rel})\n"));
        ws.save_page(&id).unwrap();
        ws.encrypt_page(&id, PASS).unwrap();
        let sealed = ws.page_attachments(&id).remove(0);
        (dir, ws, sealed)
    }

    fn content(ws: &Workspace, rel: &str) -> Vec<u8> {
        ws.read_sealed_asset(rel).unwrap().1
    }

    #[test]
    fn what_another_application_saves_is_encrypted_again() {
        let (_dir, mut ws, sealed) = sealed_file();
        let mut copies = OpenCopies::default();
        let plain = copies.write(&ws, &sealed).unwrap();
        assert_eq!(copies.write(&ws, &sealed).unwrap(), plain, "one copy per file");
        std::fs::write(&plain, b"version two, longer").unwrap();
        let (saved, failed) = copies.save_back(&mut ws);
        assert_eq!((saved.len(), failed.len()), (1, 0));
        assert_eq!(content(&ws, &sealed), b"version two, longer");
        // locking keeps a file somebody works on, quitting removes it once it is encrypted
        assert!(copies.clear(false).is_empty() && plain.exists());
        assert!(copies.clear(true).is_empty() && !plain.exists());
    }

    #[test]
    fn an_untouched_copy_goes_as_soon_as_the_vault_locks() {
        let (_dir, ws, sealed) = sealed_file();
        let mut copies = OpenCopies::default();
        let plain = copies.write(&ws, &sealed).unwrap();
        assert!(copies.clear(false).is_empty() && !plain.exists());
    }

    #[test]
    fn work_that_cannot_be_encrypted_is_never_deleted() {
        let (_dir, mut ws, sealed) = sealed_file();
        let mut copies = OpenCopies::default();
        // saved after the lock: encrypted at the next unlock
        let plain = copies.write(&ws, &sealed).unwrap();
        std::fs::write(&plain, b"saved while locked").unwrap();
        ws.lock_vault();
        assert!(copies.save_back(&mut ws).0.is_empty());
        assert_eq!(copies.clear(false), vec![plain.clone()]);
        let page = ws.pages.keys().next().unwrap().clone();
        ws.unlock_page(&page, PASS).unwrap();
        assert_eq!(copies.save_back(&mut ws).0.len(), 1);
        assert_eq!(content(&ws, &sealed), b"saved while locked");
        // the encrypted file changed elsewhere: neither side is lost
        ws.reseal_asset(&sealed, b"from the other Mac").unwrap();
        std::fs::write(&plain, b"and mine, longer than before").unwrap();
        assert_eq!(copies.save_back(&mut ws).1.len(), 1);
        assert_eq!(content(&ws, &sealed), b"from the other Mac");
        let aside = copies.clear(true);
        assert_eq!(std::fs::read(aside[0].join("lettre.docx")).unwrap(), b"and mine, longer than before");
        std::fs::remove_dir_all(recovery_dir(&ws.root)).unwrap();
    }

    #[test]
    fn a_file_saved_under_another_name_is_kept() {
        let (_dir, ws, sealed) = sealed_file();
        let mut copies = OpenCopies::default();
        let plain = copies.write(&ws, &sealed).unwrap();
        std::fs::write(plain.with_file_name("lettre 2.docx"), b"saved as").unwrap();
        assert_eq!(copies.clear(false).len(), 1);
        let aside = copies.clear(true);
        assert_eq!(std::fs::read(aside[0].join("lettre 2.docx")).unwrap(), b"saved as");
        std::fs::remove_dir_all(recovery_dir(&ws.root)).unwrap();
    }

    #[test]
    fn a_crash_loses_no_edit() {
        let (_dir, ws, sealed) = sealed_file();
        let mut copies = OpenCopies::default();
        let plain = copies.write(&ws, &sealed).unwrap();
        std::fs::write(&plain, b"typed just before the crash").unwrap();
        let session = copies.dir.clone().unwrap();
        std::mem::forget(copies);
        sweep(&session);
        assert!(!plain.exists());
        let kept: Vec<_> = std::fs::read_dir(recovery_dir(&ws.root)).unwrap().flatten().collect();
        assert_eq!(std::fs::read(kept[0].path().join("lettre.docx")).unwrap(), b"typed just before the crash");
        std::fs::remove_dir_all(recovery_dir(&ws.root)).unwrap();
    }
}
