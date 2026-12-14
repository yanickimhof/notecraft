//! Encrypted attachments on screen: the pictures of an open encrypted page are decrypted in
//! memory only; opening a file needs a temporary plain copy, removed when the vault locks and
//! when the app quits.

use eframe::egui;
use notecraft_core::vault::FILE_SUFFIX;
use notecraft_core::workspace::Workspace;
use std::cell::RefCell;
use std::collections::HashMap;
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
}

pub fn is_sealed(rel: &str) -> bool {
    rel.ends_with(FILE_SUFFIX)
}

/// Decrypt the files a page links to, so that the editor can draw them.
pub fn prime<'a>(ws: &Workspace, paths: impl Iterator<Item = &'a str>) {
    OPENED.with_borrow_mut(|cache| {
        for rel in paths.filter(|p| is_sealed(p)) {
            if cache.contains_key(rel) {
                continue;
            }
            if let Ok((name, bytes)) = ws.read_sealed_asset(rel) {
                let dims = image::ImageReader::new(std::io::Cursor::new(&bytes))
                    .with_guessed_format()
                    .ok()
                    .and_then(|r| r.into_dimensions().ok())
                    .filter(|(w, h)| *w > 0 && *h > 0);
                cache.insert(rel.to_string(), Sealed { name, bytes: bytes.into(), dims });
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
    OPENED.with_borrow_mut(|c| {
        for rel in c.keys() {
            ctx.forget_image(&uri(rel));
        }
        c.clear();
    });
}

/// Temporary plain copies made to open an encrypted file with another application.
#[derive(Default)]
pub struct OpenCopies {
    dir: Option<PathBuf>,
    files: Vec<OpenCopy>,
}

/// One plain copy, and what it held when it was last in step with the encrypted file.
struct OpenCopy {
    root: PathBuf,
    rel: String,
    path: PathBuf,
    stamp: Stamp,
    hash: u64,
}

type Stamp = Option<(std::time::SystemTime, u64)>;

fn stamp(path: &Path) -> Stamp {
    let m = std::fs::metadata(path).ok()?;
    Some((m.modified().ok()?, m.len()))
}

fn digest(bytes: &[u8]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    bytes.hash(&mut h);
    h.finish()
}

impl OpenCopies {
    /// Write a plain copy of `rel` in a folder only this user can read; returns its path.
    pub fn write(&mut self, ws: &Workspace, rel: &str) -> notecraft_core::Result<PathBuf> {
        let (name, bytes) = ws.read_sealed_asset(rel)?;
        let dir = match &self.dir {
            Some(d) => d.clone(),
            None => {
                let d = std::env::temp_dir().join(format!("notecraft-open-{}", notecraft_core::ids::new_id()));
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
        let held = OpenCopy {
            root: ws.root.clone(),
            rel: rel.to_string(),
            path: path.clone(),
            stamp: stamp(&path),
            hash: digest(&bytes),
        };
        self.files.push(held);
        Ok(path)
    }

    /// Encrypt again the copies that another application has changed. Returns the files written
    /// and, for those that could not be, the error.
    pub fn save_back(&mut self, ws: &mut Workspace) -> (Vec<String>, Vec<notecraft_core::Error>) {
        let (mut saved, mut failed) = (Vec::new(), Vec::new());
        let root = ws.root.clone();
        for f in self.files.iter_mut().filter(|f| f.root == root) {
            let now = stamp(&f.path);
            if now.is_none() || now == f.stamp {
                continue;
            }
            let Ok(bytes) = std::fs::read(&f.path) else { continue };
            let hash = digest(&bytes);
            if hash != f.hash {
                if let Err(e) = ws.reseal_asset(&f.rel, &bytes) {
                    // reported once; tried again when the file is saved again
                    f.stamp = now;
                    failed.push(e);
                    continue;
                }
                f.hash = hash;
                saved.push(f.rel.clone());
            }
            f.stamp = now;
        }
        (saved, failed)
    }

    /// Delete the plain copies. One holding changes that could not be encrypted is left where it
    /// is (returned): better a file to recover than work lost.
    pub fn clear(&mut self) -> Vec<PathBuf> {
        let mut unsaved = Vec::new();
        for f in self.files.drain(..) {
            let changed = std::fs::read(&f.path).is_ok_and(|b| digest(&b) != f.hash);
            if changed {
                unsaved.push(f.path);
            } else if let Some(own) = f.path.parent() {
                let _ = std::fs::remove_dir_all(own);
            }
        }
        if unsaved.is_empty() {
            if let Some(dir) = self.dir.take() {
                let _ = std::fs::remove_dir_all(dir);
            }
        }
        unsaved
    }

    /// Copies left by a session that did not end normally.
    pub fn remove_stale() {
        let Ok(rd) = std::fs::read_dir(std::env::temp_dir()) else { return };
        for e in rd.flatten() {
            if e.file_name().to_string_lossy().starts_with("notecraft-open-") {
                let _ = std::fs::remove_dir_all(e.path());
            }
        }
    }
}

impl Drop for OpenCopies {
    fn drop(&mut self) {
        let _ = self.clear();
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

        let mut copies = OpenCopies::default();
        let copy = copies.write(&w, &sealed).unwrap();
        assert_eq!(std::fs::read(&copy).unwrap(), b"CONTENT");
        assert_eq!(copy.file_name().unwrap(), "report.pdf");
        copies.clear();
        assert!(!copy.exists(), "the plain copy is gone");

        forget(&egui::Context::default());
        w.lock_vault();
        assert!(picture(&w.root, &sealed).is_none() && about(&sealed).is_none());
    }
}

#[cfg(test)]
mod edited_copy_tests {
    use super::*;

    #[test]
    fn what_another_application_saves_is_encrypted_again_before_the_copy_goes() {
        let dir = tempfile::tempdir().unwrap();
        let mut ws = Workspace::open(dir.path()).unwrap();
        let id = ws.create_page(None, "A").unwrap();
        let rel = ws.add_asset_bytes("lettre.docx", b"version one").unwrap();
        ws.pages.get_mut(&id).unwrap().blocks = notecraft_core::blocks::from_markdown(&format!("[x]({rel})\n"));
        ws.save_page(&id).unwrap();
        ws.encrypt_page(&id, "correct horse battery staple").unwrap();
        let sealed = ws.page_attachments(&id).remove(0);
        let mut copies = OpenCopies::default();
        let plain = copies.write(&ws, &sealed).unwrap();
        std::fs::write(&plain, b"version two, longer").unwrap();
        let (saved, failed) = copies.save_back(&mut ws);
        assert_eq!((saved.len(), failed.len()), (1, 0));
        assert!(copies.clear().is_empty() && !plain.exists());
        assert_eq!(ws.read_sealed_asset(&sealed).unwrap().1, b"version two, longer");
        // changes that cannot be encrypted keep their file
        let plain = copies.write(&ws, &sealed).unwrap();
        std::fs::write(&plain, b"version three").unwrap();
        ws.lock_vault();
        assert_eq!(copies.save_back(&mut ws).1.len(), 1);
        assert_eq!(copies.clear(), vec![plain.clone()]);
        assert!(plain.exists());
        std::fs::remove_dir_all(plain.parent().unwrap().parent().unwrap()).unwrap();
    }
}
