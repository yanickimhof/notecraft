//! Encrypted pages: passphrase, lock and unlock (split out of mod.rs, unchanged).

use super::*;
use crate::vault::{VaultKey, FILE_SUFFIX};
use std::collections::HashSet;

/// What encrypting a page, or a page and its sub-pages, would touch or has touched.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct VaultReport {
    /// Ids of the pages concerned.
    pub pages: Vec<String>,
    /// Attachments of those pages, as workspace relative paths.
    pub files: Vec<String>,
    /// Attachments also used by another document: their plain copy stays readable there.
    pub shared: Vec<String>,
    /// Databases inside the tree: their rows cannot be encrypted.
    pub databases: usize,
    /// Titles of pages whose layout the editor cannot keep exactly (imported web or mail
    /// content): the words stay, quotes or nesting may be simplified.
    pub reshaped: Vec<String>,
}

/// Whether reading back the Markdown written for these blocks gives other blocks. Blank lines and
/// trailing spaces do not count.
fn reshapes(blocks: &[blocks::Block]) -> bool {
    let shape = |b: &[blocks::Block]| -> Vec<(blocks::BlockKind, u8, String)> {
        b.iter()
            .filter(|b| !(matches!(b.kind, blocks::BlockKind::Paragraph) && b.text.trim().is_empty()))
            .map(|b| {
                let text = b.text.lines().map(str::trim_end).filter(|l| !l.is_empty()).collect::<Vec<_>>();
                (b.kind.clone(), b.depth, text.join("\n"))
            })
            .collect()
    };
    shape(blocks) != shape(&blocks::from_markdown(&blocks::to_markdown(blocks)))
}

/// Whether the text of a page file is that of an encrypted page.
fn is_encrypted_file(text: &str) -> bool {
    crate::page::Page::parse(text, "").is_ok_and(|p| p.meta.encrypted)
}

/// Cleaning put off while many pages are encrypted.
#[derive(Default, serde::Serialize, serde::Deserialize)]
pub(super) struct PutOff {
    pages: Vec<String>,
    plain: Vec<String>,
}

/// Every string inside a property value.
fn strings(v: &serde_json::Value, out: &mut Vec<String>) {
    match v {
        serde_json::Value::String(s) => out.push(s.clone()),
        serde_json::Value::Array(a) => a.iter().for_each(|v| strings(v, out)),
        serde_json::Value::Object(o) => o.values().for_each(|v| strings(v, out)),
        _ => {}
    }
}

fn unlock_first() -> Error {
    Error::Invalid("unlock the encrypted page first: what goes into it is encrypted".into())
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = |c: u8| char::from(c).to_digit(16);
        if b[i] == b'%' && i + 2 < b.len() {
            if let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2])) {
                out.push((h * 16 + l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| s.to_string())
}

/// Is `rel` linked in `text` (and not merely the start of a longer name)?
fn linked(text: &str, rel: &str) -> bool {
    text.match_indices(rel).any(|(i, _)| ends_link(&text[i + rel.len()..]))
}

/// Whether a link target can end where `rest` starts: its closing sign, a title, a fragment.
fn ends_link(rest: &str) -> bool {
    rest.starts_with(" \"")
        || rest.starts_with(" '")
        || rest.chars().next().is_none_or(|c| matches!(c, ')' | '>' | '"' | '\'' | ']' | '|' | '#' | '?' | '\n' | '\r'))
}

/// Whether the `assets/` found at `i` is part of a web address, which is not a file of ours.
fn in_web_address(text: &str, i: usize) -> bool {
    let before = &text[..i];
    let start = before
        .char_indices()
        .rev()
        .find(|(_, c)| c.is_whitespace() || matches!(c, '(' | '<' | '"' | '\'' | '[' | '|'))
        .map_or(0, |(n, c)| n + c.len_utf8());
    let token = before[start..].to_ascii_lowercase();
    token.contains("http://") || token.contains("https://")
}

/// Every `assets/…` path in `text` that stops where a link target can stop.
fn link_ends(text: &str) -> impl Iterator<Item = &str> {
    text.match_indices("assets/").filter(move |(i, _)| !in_web_address(text, *i)).flat_map(move |(i, _)| {
        let tail = text[i..].split(['\n', '\r']).next().unwrap_or_default();
        tail.match_indices([')', '>', '"', '\'', ']', '|', '#', '?'])
            .map(move |(n, _)| tail[..n].trim_end())
            .chain(std::iter::once(tail.trim_end()))
    })
}

/// Only a plain file under `assets/` is ever erased on the word of a list kept on disk.
fn erasable(root: &Path, rel: &str) -> bool {
    let path = Path::new(rel);
    let mut parts = path.components();
    let inside = matches!(parts.next(), Some(std::path::Component::Normal(d)) if d == ASSETS_DIR)
        && parts.clone().next().is_some()
        && parts.all(|c| matches!(c, std::path::Component::Normal(_)));
    if !inside || rel.ends_with(FILE_SUFFIX) {
        return false;
    }
    // a folder that is a link to somewhere else is not followed
    let file = root.join(path);
    let real = file.parent().and_then(|p| p.canonicalize().ok());
    let assets = root.join(ASSETS_DIR).canonicalize().ok();
    matches!((real, assets), (Some(r), Some(a)) if r.starts_with(&a))
}

/// Whether `rel` names an attachment of this workspace.
fn is_asset(root: &Path, rel: &str) -> bool {
    rel.len() < 1024 && !rel.contains("..") && !rel.contains("/.") && root.join(rel).is_file()
}

/// Every file under `dir`, hidden ones left out.
fn files_under(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        if e.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        if e.path().is_dir() {
            files_under(&e.path(), out);
        } else {
            out.push(e.path());
        }
    }
}

impl Workspace {
    // ------------------------------------------------------------------ vault

    pub fn is_encrypted(&self, id: &str) -> bool {
        self.pages.get(id).is_some_and(|p| p.meta.encrypted)
    }

    pub fn is_page_locked(&self, id: &str) -> bool {
        self.pages.get(id).is_some_and(|p| p.is_locked())
    }

    /// Whether the passphrase of this session is known (pages unlock without asking again).
    pub fn vault_is_open(&self) -> bool {
        self.vault_pass.is_some()
    }

    /// Whether the workspace already has encrypted pages (so a passphrase exists).
    pub fn has_vault(&self) -> bool {
        self.pages.values().any(|p| p.meta.encrypted)
    }

    /// Check a passphrase against an existing encrypted page (true when there is none yet).
    pub(super) fn passphrase_fits(&self, pass: &str) -> bool {
        if let Some(known) = &self.vault_pass {
            return known == pass;
        }
        match self.pages.values().find_map(|p| p.cipher.as_ref().filter(|_| p.meta.encrypted)) {
            Some(cipher) => crate::vault::open(pass, cipher).is_ok(),
            None => true,
        }
    }

    /// Unlock one encrypted page with the passphrase; the passphrase is kept for the session.
    pub fn unlock_page(&mut self, id: &str, pass: &str) -> Result<()> {
        // an open page is left alone: the text it was loaded with is older than what it holds
        if self.pages.get(id).is_some_and(|p| p.meta.encrypted && p.key.is_some()) {
            if !self.passphrase_fits(pass) {
                return Err(Error::Invalid("wrong passphrase".into()));
            }
            self.vault_pass = Some(pass.to_string());
            return Ok(());
        }
        let p = self.pages.get_mut(id).ok_or_else(|| Error::NotFound(id.into()))?;
        let Some(cipher) = p.cipher.clone().filter(|_| p.meta.encrypted) else { return Ok(()) };
        let known = self.vault_pass.as_deref() == Some(pass);
        if !known {
            self.keys().clear();
        }
        let (text, key) = self.open_cached(pass, &cipher)?;
        let p = self.pages.get_mut(id).ok_or_else(|| Error::NotFound(id.into()))?;
        p.blocks = blocks::from_markdown(&text);
        p.key = Some(key);
        self.vault_pass = Some(pass.to_string());
        self.replay_pending();
        Ok(())
    }

    /// Unlock a page with the session passphrase, if known. Returns whether the page is readable.
    pub fn unlock_page_if_known(&mut self, id: &str) -> bool {
        if !self.is_page_locked(id) {
            return true;
        }
        match self.vault_pass.clone() {
            Some(pw) => self.unlock_page(id, &pw).is_ok(),
            None => false,
        }
    }

    /// Encrypt a page: its body and its attachments become unreadable without the passphrase.
    /// Earlier plain copies in the automatic backups are erased. The first encrypted page
    /// sets the passphrase; later ones must use the same.
    pub fn encrypt_page(&mut self, id: &str, pass: &str) -> Result<()> {
        self.check_passphrase(pass)?;
        if self.is_encrypted(id) {
            return Ok(());
        }
        let key = self.session_key(pass)?;
        self.encrypt_with(id, pass, key)?;
        self.scrub_index();
        Ok(())
    }

    /// The key for something placed in `parent`: `None` when that is not an encrypted page. An
    /// error when it is one and no passphrase is known, so that nothing lands there in clear.
    pub(super) fn inherited_key(&mut self, parent: Option<&str>) -> Result<Option<VaultKey>> {
        let Some(p) = parent.and_then(|id| self.pages.get(id)).filter(|p| p.meta.encrypted) else {
            return Ok(None);
        };
        if let Some(key) = &p.key {
            return Ok(Some(key.clone()));
        }
        let pass = self.vault_pass.clone().ok_or_else(unlock_first)?;
        Ok(Some(self.session_key(&pass)?))
    }

    /// The pages a move of `doc` under `parent` has to encrypt.
    pub(super) fn pages_to_encrypt_on_move(&self, doc: &DocId, parent: Option<&str>) -> Result<Vec<String>> {
        let has_database =
            matches!(doc, DocId::Database(_)) || self.descendants(doc).iter().any(|d| matches!(d, DocId::Database(_)));
        let into_encrypted = parent.and_then(|p| self.pages.get(p)).is_some_and(|p| p.meta.encrypted);
        let was_inside =
            matches!(self.parent(doc), Some(DocId::Page(p)) if self.pages.get(&p).is_some_and(|p| p.meta.encrypted));
        if has_database && into_encrypted && !was_inside {
            self.refuse_database_inside(parent)?;
        }
        let DocId::Page(id) = doc else { return Ok(Vec::new()) };
        if !parent.and_then(|p| self.pages.get(p)).is_some_and(|p| p.meta.encrypted) {
            return Ok(Vec::new());
        }
        let pages: Vec<String> = self.page_tree(id).into_iter().filter(|p| !self.is_encrypted(p)).collect();
        if pages.is_empty() {
            return Ok(pages);
        }
        if self.vault_pass.is_none() {
            return Err(unlock_first());
        }
        for p in &pages {
            self.ensure_unlocked(&DocId::Page(p.clone()))?;
            self.ensure_current(p)?;
            self.ensure_sealable(p)?;
        }
        Ok(pages)
    }

    pub(super) fn encrypt_moved(&mut self, pages: &[String]) -> Result<()> {
        let Some(pass) = self.vault_pass.clone().filter(|_| !pages.is_empty()) else { return Ok(()) };
        let key = self.session_key(&pass)?;
        self.encrypt_many(pages, &pass, &key)
    }

    /// Open every encrypted page the passphrase of this session opens.
    pub(super) fn open_all_encrypted(&mut self) {
        let Some(pass) = self.vault_pass.clone() else { return };
        let closed: Vec<String> =
            self.pages.values().filter(|p| p.meta.encrypted && p.is_locked()).map(|p| p.meta.id.clone()).collect();
        for id in closed {
            if let Err(e) = self.unlock_page(&id, &pass) {
                crate::log::warn(&format!("could not open an encrypted page: {e}"));
            }
        }
    }

    /// The key new content is sealed with: one per session, so that reopening many pages asks
    /// for one derivation from the passphrase and not one per page. Each item has its own nonce.
    fn session_key(&mut self, pass: &str) -> Result<VaultKey> {
        if self.vault_pass.as_deref() != Some(pass) {
            self.keys().clear();
            self.vault_pass = Some(pass.to_string());
        }
        if let Some(key) = self.keys().first() {
            return Ok(key.clone());
        }
        let key = VaultKey::new(pass)?;
        self.keys().push(key.clone());
        Ok(key)
    }

    /// Encrypt several pages. Old backups and plain files are cleared after every few pages: each
    /// sweep reads the whole workspace.
    fn encrypt_many(&mut self, pages: &[String], pass: &str, key: &VaultKey) -> Result<()> {
        for p in pages.iter().filter(|p| !self.is_encrypted(p)) {
            self.ensure_current(p)?;
            self.ensure_sealable(p)?;
        }
        let mut done = Ok(());
        for batch in pages.chunks(50) {
            self.deferred = Some(Default::default());
            done = batch.iter().try_for_each(|p| self.encrypt_with(p, pass, key.clone()));
            self.sweep();
            if done.is_err() {
                break;
            }
        }
        self.scrub_index();
        done
    }

    /// Do the cleaning put off during a batch.
    fn sweep(&mut self) {
        let Some(put_off) = self.deferred.take() else { return };
        self.clean(put_off);
    }

    /// Erase the old backups of pages that are encrypted on disk, and the plain files nothing
    /// shows any more; then strike them from the journal.
    fn clean(&mut self, what: PutOff) {
        let base = self.snapshot_dir();
        let plain: Vec<String> = what.plain.iter().filter(|r| erasable(&self.root, r)).cloned().collect();
        let sealed: Vec<String> = what
            .pages
            .iter()
            .filter(|id| {
                let file = self.pages.get(*id).and_then(|p| p.path.as_ref());
                file.and_then(|f| fs::read_to_string(f).ok()).is_some_and(|t| is_encrypted_file(&t))
            })
            .cloned()
            .collect();
        crate::backup::purge_pages(&base, &sealed);
        // files that could not be checked stay in the journal for the next time
        let mut checked = true;
        if !plain.is_empty() {
            let (kept, complete) = self.used_outside(&plain, &[], true);
            checked = complete;
            let kept: HashSet<String> = kept.into_iter().collect();
            let unused: Vec<String> = plain.iter().filter(|r| !kept.contains(*r)).cloned().collect();
            for rel in &unused {
                let _ = fs::remove_file(self.root.join(rel));
            }
            crate::backup::purge_files(&base, &unused);
        }
        self.journal(|j| {
            j.pages.retain(|p| !what.pages.contains(p));
            if checked {
                j.plain.retain(|r| !what.plain.contains(r));
            }
        });
    }

    fn journal_path(&self) -> PathBuf {
        self.root.join(".notecraft").join("pending-cleanup.json")
    }

    fn pending(&self) -> PutOff {
        fs::read(self.journal_path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    /// The list of what is still to be erased, kept on disk so that a crash does not forget it.
    fn journal(&self, change: impl FnOnce(&mut PutOff)) {
        let mut j = self.pending();
        change(&mut j);
        let path = self.journal_path();
        if j.pages.is_empty() && j.plain.is_empty() {
            let _ = fs::remove_file(path);
            return;
        }
        let written = serde_json::to_vec(&j).map_err(Error::from).and_then(|b| {
            if let Some(dir) = path.parent() {
                fs::create_dir_all(dir)?;
            }
            Ok(atomic_write(&path, &b)?)
        });
        if let Err(e) = written {
            crate::log::warn(&format!("could not note what is left to erase: {e}"));
        }
    }

    /// Finish the erasing an interrupted run left, once the passphrase is known.
    fn replay_pending(&mut self) {
        if self.deferred.is_some() || self.vault_pass.is_none() {
            return;
        }
        let j = self.pending();
        if !j.pages.is_empty() || !j.plain.is_empty() {
            self.clean(j);
            self.scrub_index();
        }
    }

    /// Refuse to change a page whose file was changed by someone else, or that has two versions.
    fn ensure_current(&self, id: &str) -> Result<()> {
        if self.conflicts.iter().any(|c| c.doc == DocId::Page(id.to_string())) {
            return Err(Error::Invalid("this page has a conflicting copy: resolve it first".into()));
        }
        let file = self.pages.get(id).and_then(|p| p.path.as_deref());
        if self.changed_underneath(file).is_some() {
            return Err(Error::Invalid("the page changed outside the app: reload it first".into()));
        }
        Ok(())
    }

    pub(super) fn refuse_database_inside(&self, parent: Option<&str>) -> Result<()> {
        if parent.and_then(|p| self.pages.get(p)).is_some_and(|p| p.meta.encrypted) {
            return Err(Error::Invalid("databases cannot be encrypted: keep them outside encrypted pages".into()));
        }
        Ok(())
    }

    /// What the version of page `id` kept beside `on_disk` is written as: encrypted when the
    /// other version is, so that sealing a page elsewhere never leaves our text in clear.
    pub(crate) fn conflict_text(&mut self, id: &str, on_disk: &Path) -> Result<String> {
        let theirs = fs::read_to_string(on_disk).is_ok_and(|t| is_encrypted_file(&t));
        let original = self.pages.get(id).ok_or_else(|| Error::NotFound(id.into()))?.clone();
        let mut mine = original.clone();
        if theirs && !mine.meta.encrypted {
            if let Some(pass) = self.vault_pass.clone() {
                mine.meta.encrypted = true;
                mine.key = Some(self.session_key(&pass)?);
            }
        }
        if !mine.meta.encrypted || mine.key.is_none() {
            return mine.render();
        }
        // files just added to our version are encrypted with it; the plain ones are erased at
        // the next unlock, once every version has been looked at
        // files the other version already encrypted (the plain ones are gone) are followed there
        if theirs {
            let moves = self.sealed_by_name(on_disk);
            relink(&mut mine, &moves);
        }
        self.pages.insert(id.to_string(), mine);
        let sealed = self.seal_attachments(id);
        let text = self.pages[id].render();
        self.pages.insert(id.to_string(), original);
        sealed?;
        text
    }

    /// For each encrypted file of the page written at `file`, the plain link it replaced, when
    /// that plain file is gone.
    fn sealed_by_name(&self, file: &Path) -> Vec<(String, String)> {
        let Some(pass) = self.vault_pass.as_deref() else { return Vec::new() };
        let page = fs::read_to_string(file).ok().and_then(|t| crate::page::Page::parse(&t, "").ok());
        let Some(mut page) = page else { return Vec::new() };
        let Some(Ok((body, _))) = page.cipher.as_deref().map(|c| self.open_cached(pass, c)) else {
            return Vec::new();
        };
        page.blocks = blocks::from_markdown(&body);
        let mut moves = Vec::new();
        for sealed in self.attachments_of(&page).into_iter().filter(|f| f.ends_with(FILE_SUFFIX)) {
            let Ok((name, _)) = self.open_sealed(&sealed) else { continue };
            let plain = format!("{ASSETS_DIR}/{name}");
            if !self.root.join(&plain).exists() {
                moves.push((plain, sealed));
            }
        }
        moves
    }

    /// Encrypt `page`, another version of a page that is encrypted.
    pub(crate) fn keep_encrypted(&mut self, page: &mut crate::page::Page) -> Result<()> {
        if !page.meta.encrypted {
            let pass = self.vault_pass.clone().ok_or_else(unlock_first)?;
            page.meta.encrypted = true;
            page.key = Some(self.session_key(&pass)?);
        }
        Ok(())
    }

    fn keys(&self) -> std::sync::MutexGuard<'_, Vec<VaultKey>> {
        self.vault_keys.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Open a page body, trying the keys already derived before deriving one more.
    pub(super) fn open_cached(&self, pass: &str, cipher: &str) -> Result<(String, VaultKey)> {
        let mut keys = self.keys();
        for k in keys.iter() {
            if let Ok(text) = crate::vault::open_with(k, cipher) {
                return Ok((text, k.clone()));
            }
        }
        let (text, key) = crate::vault::open(pass, cipher)?;
        keys.push(key.clone());
        Ok((text, key))
    }

    /// Write new content into an encrypted attachment (it was edited in another application).
    pub fn reseal_asset(&mut self, rel: &str, bytes: &[u8]) -> Result<()> {
        if !rel.ends_with(FILE_SUFFIX) || rel.contains("..") {
            return Err(Error::Invalid("not an encrypted file".into()));
        }
        let target = self.root.join(rel);
        // the key must open the file as it is: the passphrase of a file never changes under it
        let (key, name, _) = self.open_keyed(&fs::read(&target)?)?;
        let sealed = key.seal_file(&name, bytes)?;
        if key.open_file(&sealed)?.1 != bytes {
            return Err(Error::Invalid(format!("could not verify the encrypted copy of {name}")));
        }
        Ok(atomic_write(&target, &sealed)?)
    }

    fn scrub_index(&mut self) {
        if let Err(e) = self.index.scrub() {
            crate::log::warn(&format!("could not clean the search index: {e}"));
        }
    }

    fn encrypt_with(&mut self, id: &str, pass: &str, key: VaultKey) -> Result<()> {
        if self.is_encrypted(id) {
            return Ok(());
        }
        self.ensure_unlocked(&DocId::Page(id.to_string()))?;
        self.ensure_current(id)?;
        self.ensure_sealable(id)?;
        let before = self.pages.get(id).ok_or_else(|| Error::NotFound(id.into()))?.clone();
        let p = self.pages.get_mut(id).ok_or_else(|| Error::NotFound(id.into()))?;
        p.meta.encrypted = true;
        p.key = Some(key);
        p.touch();
        self.vault_pass = Some(pass.to_string());
        self.journal(|j| j.pages.push(id.to_string()));
        if let Err(e) = self.save_page(id) {
            // the file still holds the plain page: the page in memory says so too
            self.pages.insert(id.to_string(), before);
            return Err(e);
        }
        // the file changed elsewhere: our version went to a conflicted copy and the page file is
        // still plain, so its history must stay
        let written = self.pages.get(id).and_then(|p| p.path.as_ref()).and_then(|f| fs::read_to_string(f).ok());
        if !written.is_some_and(|t| is_encrypted_file(&t)) {
            // after a conflict the page already holds the version on disk: leave it
            if self.pages.get(id).is_some_and(|p| p.meta.encrypted) {
                self.pages.insert(id.to_string(), before);
            }
            return Err(Error::Invalid("the page changed outside the app: reload it, then encrypt".into()));
        }
        match &mut self.deferred {
            Some(put_off) => put_off.pages.push(id.to_string()),
            None => {
                crate::backup::purge_page(&self.snapshot_dir(), id);
                self.journal(|j| j.pages.retain(|p| p != id));
            }
        }
        let _ = self.index.emb_remove(&DocId::Page(id.to_string()).key());
        Ok(())
    }

    fn check_passphrase(&self, pass: &str) -> Result<()> {
        if pass.chars().count() < 8 {
            return Err(Error::Invalid("the passphrase needs at least 8 characters".into()));
        }
        if !self.passphrase_fits(pass) {
            return Err(Error::Invalid("wrong passphrase".into()));
        }
        Ok(())
    }

    /// The passphrase of this session, when the vault is open.
    pub fn session_passphrase(&self) -> Option<String> {
        self.vault_pass.clone()
    }

    /// The page and every page inside it, parents first.
    pub(super) fn page_tree(&self, id: &str) -> Vec<String> {
        let top = DocId::Page(id.to_string());
        let mut out = vec![id.to_string()];
        out.extend(self.descendants(&top).into_iter().filter_map(|d| match d {
            DocId::Page(p) => Some(p),
            _ => None,
        }));
        out
    }

    /// What encrypting this page (and, with `subpages`, the pages inside it) would touch.
    pub fn encryption_preview(&self, id: &str, subpages: bool) -> VaultReport {
        let pages = if subpages { self.page_tree(id) } else { vec![id.to_string()] };
        let mut r = VaultReport { pages, ..Default::default() };
        if subpages {
            r.databases = self
                .descendants(&DocId::Page(id.to_string()))
                .iter()
                .filter(|d| matches!(d, DocId::Database(_)))
                .count();
        }
        r.reshaped = r
            .pages
            .iter()
            .filter_map(|p| self.pages.get(p))
            .filter(|p| !p.meta.encrypted && reshapes(&p.blocks))
            .map(|p| p.meta.title.clone())
            .collect();
        for pid in &r.pages {
            for f in self.page_attachments(pid) {
                if !r.files.contains(&f) {
                    r.files.push(f);
                }
            }
        }
        let inside: Vec<PathBuf> = r.pages.iter().filter_map(|p| self.pages.get(p)?.path.clone()).collect();
        r.shared = self.used_outside(&r.files, &inside, false).0;
        r
    }

    /// Encrypt a page and every page inside it. Nothing is changed when one of them is protected.
    pub fn encrypt_tree(&mut self, id: &str, pass: &str) -> Result<VaultReport> {
        self.check_passphrase(pass)?;
        let report = self.encryption_preview(id, true);
        for pid in &report.pages {
            self.ensure_unlocked(&DocId::Page(pid.clone()))?;
        }
        let key = self.session_key(pass)?;
        self.encrypt_many(&report.pages, pass, &key)?;
        Ok(report)
    }

    /// Remove the encryption of a page and of every page inside it.
    pub fn decrypt_tree(&mut self, id: &str, pass: &str) -> Result<usize> {
        let ids: Vec<String> = self.page_tree(id).into_iter().filter(|p| self.is_encrypted(p)).collect();
        // open everything before writing anything
        for pid in &ids {
            self.ensure_unlocked(&DocId::Page(pid.clone()))?;
            self.ensure_current(pid)?;
            if self.is_page_locked(pid) {
                self.unlock_page(pid, pass)?;
            }
        }
        for pid in &ids {
            self.decrypt_page(pid)?;
        }
        Ok(ids.len())
    }

    /// Remove the encryption of an unlocked page (body and attachments are stored plain again).
    pub fn decrypt_page(&mut self, id: &str) -> Result<()> {
        let p = self.pages.get(id).ok_or_else(|| Error::NotFound(id.into()))?;
        if !p.meta.encrypted {
            return Ok(());
        }
        if p.key.is_none() {
            return Err(Error::Invalid("unlock the page first".into()));
        }
        self.ensure_current(id)?;
        let sealed: Vec<String> = self.page_attachments(id).into_iter().filter(|f| f.ends_with(FILE_SUFFIX)).collect();
        // decrypt every attachment before writing any: a damaged one stops here
        let mut opened = Vec::new();
        for rel in &sealed {
            opened.push((rel.clone(), self.open_sealed(rel)?));
        }
        let mut plain = Vec::new();
        let mut written = Vec::new();
        let mut failed = None;
        for (rel, (name, bytes)) in &opened {
            // a file another page already brought back is used again, not copied a second time
            let same = format!("{ASSETS_DIR}/{name}");
            if !name.contains(['/', '\\']) && fs::read(self.root.join(&same)).is_ok_and(|b| &b == bytes) {
                plain.push((rel.clone(), same));
                continue;
            }
            match self.add_asset_bytes(name, bytes) {
                Ok(new) => {
                    written.push(new.clone());
                    plain.push((rel.clone(), new));
                }
                Err(e) => {
                    failed = Some(e);
                    break;
                }
            }
        }
        let before = self.pages[id].clone();
        if failed.is_none() {
            if let Some(p) = self.pages.get_mut(id) {
                relink(p, &plain);
                p.meta.encrypted = false;
                p.key = None;
                p.cipher = None;
                p.touch();
            }
            failed = self.save_page(id).err();
        }
        if let Some(e) = failed {
            // nothing stays in clear for a page that is still encrypted
            for rel in &written {
                let _ = fs::remove_file(self.root.join(rel));
            }
            self.pages.insert(id.to_string(), before);
            return Err(e);
        }
        // the encrypted files stay: versions of the page in the history still link to them
        Ok(())
    }

    /// Attachments linked by a page (nothing for a page that is locked).
    pub fn page_attachments(&self, id: &str) -> Vec<String> {
        self.pages.get(id).map(|p| self.attachments_of(p)).unwrap_or_default()
    }

    fn attachments_of(&self, p: &crate::page::Page) -> Vec<String> {
        let mut text = format!("{}\n{})", blocks::to_markdown(&p.blocks), p.meta.cover);
        if !text.contains("assets/") {
            return Vec::new();
        }
        if text.contains('%') {
            text.push_str(&percent_decode(&text));
        }
        let mut found: Vec<String> = Vec::new();
        let mut seen = HashSet::new();
        for rel in link_ends(&text) {
            if seen.insert(rel) && is_asset(&self.root, rel) {
                found.push(rel.to_string());
            }
        }
        for b in &p.blocks {
            let (blocks::BlockKind::Image { path } | blocks::BlockKind::File { path }) = &b.kind else { continue };
            let inside = path.starts_with("assets/") && !path.contains("..");
            if inside && !found.contains(path) && self.root.join(path).is_file() {
                found.push(path.clone());
            }
        }
        found
    }

    /// Refuse to encrypt a page one of whose links could not be pointed at the encrypted file:
    /// the file would stay in clear, or the link would lead nowhere.
    fn ensure_sealable(&self, id: &str) -> Result<()> {
        let Some(p) = self.pages.get(id).filter(|p| !p.is_locked()) else { return Ok(()) };
        let plain: Vec<String> = self.attachments_of(p).into_iter().filter(|f| !f.ends_with(FILE_SUFFIX)).collect();
        if plain.is_empty() {
            return Ok(());
        }
        let moves: Vec<(String, String)> =
            plain.iter().map(|f| (f.clone(), format!("{ASSETS_DIR}/enc-check{FILE_SUFFIX}"))).collect();
        let mut trial = p.clone();
        relink(&mut trial, &moves);
        match self.attachments_of(&trial).into_iter().find(|f| plain.contains(f)) {
            Some(f) => Err(Error::Invalid(format!("a link in \"{}\" cannot be rewritten: {f}", p.meta.title))),
            None => Ok(()),
        }
    }

    /// The text of every document file except `skip`, encrypted pages opened when the vault is,
    /// and whether every one of them could be read.
    fn texts_except(&self, skip: &[PathBuf]) -> (Vec<String>, bool) {
        let mut complete = true;
        let mut files = Vec::new();
        files_under(&self.root.join(PAGES_DIR), &mut files);
        files_under(&self.root.join(DBS_DIR), &mut files);
        let mut out: Vec<String> = Vec::new();
        for f in files.iter().filter(|f| !skip.contains(f)) {
            let Ok(text) = fs::read_to_string(f) else { continue };
            // an encrypted file that no loaded page stands for: a conflicted copy
            if text.contains(crate::vault::BEGIN) && !self.pages.values().any(|p| p.path.as_ref() == Some(f)) {
                let copy = crate::page::Page::parse(&text, "").ok().filter(|p| p.meta.encrypted);
                if let Some(cipher) = copy.and_then(|p| p.cipher) {
                    match self.vault_pass.as_deref().map(|pw| self.open_cached(pw, &cipher)) {
                        Some(Ok((body, _))) => out.push(body),
                        _ => complete = false,
                    }
                }
            }
            out.push(layout::from_disk(&text));
        }
        for p in self.pages.values().filter(|p| p.meta.encrypted) {
            if p.path.as_ref().is_some_and(|f| skip.contains(f)) {
                continue;
            }
            if !p.is_locked() {
                out.push(blocks::to_markdown(&p.blocks));
                continue;
            }
            match (&self.vault_pass, &p.cipher) {
                (Some(pw), Some(c)) => match self.open_cached(pw, c) {
                    Ok((text, _)) => out.push(text),
                    Err(_) => complete = false,
                },
                _ => complete = false,
            }
        }
        (out, complete)
    }

    /// Those of `rels` that a document outside `skip` mentions. Erring on this side only keeps a
    /// file: a different spelling of the same name (letter case, accent form, `%20`, YAML quoting)
    /// still counts.
    fn used_outside(&self, rels: &[String], skip: &[PathBuf], deleting: bool) -> (Vec<String>, bool) {
        if rels.is_empty() {
            return (Vec::new(), true);
        }
        let (mut texts, complete) = self.texts_except(skip);
        if deleting && !complete {
            return (rels.to_vec(), false);
        }
        // loaded values, free of any quoting done by the file format
        for db in self.dbs.values() {
            texts.push(db.schema.cover.clone());
            for row in db.rows.values().chain(db.templates.values()) {
                texts.push(row.meta.cover.clone());
                texts.push(blocks::to_markdown(&row.blocks));
                if let Ok(v) = serde_json::to_value(&row.meta.properties) {
                    strings(&v, &mut texts);
                }
            }
        }
        for p in self.pages.values().filter(|p| !p.path.as_ref().is_some_and(|f| skip.contains(f))) {
            texts.push(p.meta.cover.clone());
            texts.push(blocks::to_markdown(&p.blocks));
        }
        texts.extend(texts.iter().filter(|t| t.contains('%')).map(|t| percent_decode(t)).collect::<Vec<_>>());
        let mut all = Vec::new();
        files_under(&self.root.join(ASSETS_DIR), &mut all);
        let all: HashSet<String> = all.iter().map(|f| rel_string(&self.root, f)).collect();
        let longest = all.iter().map(String::len).max().unwrap_or(0);
        let mut used: HashSet<&str> = HashSet::new();
        let mut others: Vec<PathBuf> = Vec::new();
        for t in &texts {
            // where a link clearly ends
            for rel in link_ends(t) {
                if let Some(found) = all.get(rel) {
                    used.insert(found);
                } else if is_asset(&self.root, rel) {
                    others.push(self.root.join(rel));
                }
            }
            // and, in running text, the longest file name that starts at each mention
            for (i, _) in t.match_indices("assets/") {
                let tail = &t[i..];
                let mut ends: Vec<usize> =
                    tail.char_indices().map(|(n, c)| n + c.len_utf8()).take_while(|n| *n <= longest).collect();
                ends.reverse();
                if let Some(found) = ends.into_iter().find_map(|n| all.get(&tail[..n])) {
                    used.insert(found);
                }
            }
        }
        let found = rels
            .iter()
            .filter(|rel| {
                used.contains(rel.as_str()) || {
                    let file = self.root.join(rel);
                    others.iter().any(|m| fsutil::same_file(m, &file))
                }
            })
            .cloned()
            .collect();
        (found, complete)
    }

    /// Delete files no document other than page `id` links to, and their backed up copies.
    fn drop_unused(&mut self, rels: &[String], id: &str) {
        let own = self.pages.get(id).and_then(|p| p.path.clone());
        let (mut kept, complete) = self.used_outside(rels, own.as_slice(), true);
        if let Some(p) = self.pages.get(id) {
            let text = format!("{}\n{})", blocks::to_markdown(&p.blocks), p.meta.cover);
            kept.extend(rels.iter().filter(|rel| linked(&text, rel)).cloned());
        }
        let unused: Vec<String> =
            rels.iter().filter(|rel| !kept.contains(rel) && erasable(&self.root, rel)).cloned().collect();
        for rel in &unused {
            let _ = fs::remove_file(self.root.join(rel));
        }
        crate::backup::purge_files(&self.snapshot_dir(), &unused);
        if complete {
            self.journal(|j| j.plain.retain(|r| !rels.contains(r)));
        }
    }

    /// Encrypt the plain attachments of an open encrypted page and point the page at the
    /// encrypted files. Each one is read back before use. Returns the plain files to drop once
    /// the page itself is written.
    pub(super) fn seal_attachments(&mut self, id: &str) -> Result<Vec<String>> {
        let Some(key) = self.pages.get(id).filter(|p| p.meta.encrypted).and_then(|p| p.key.clone()) else {
            return Ok(Vec::new());
        };
        let plain: Vec<String> = self.page_attachments(id).into_iter().filter(|f| !f.ends_with(FILE_SUFFIX)).collect();
        let mut moved = Vec::new();
        for rel in &plain {
            let path = self.root.join(rel);
            let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "file".into());
            let ext = path.extension().map(|e| format!(".{}", e.to_string_lossy().to_lowercase())).unwrap_or_default();
            let bytes = fs::read(&path)?;
            let sealed = format!("{ASSETS_DIR}/enc-{}{ext}{FILE_SUFFIX}", crate::ids::new_id());
            let target = self.root.join(&sealed);
            atomic_write(&target, &key.seal_file(&name, &bytes)?)?;
            if key.open_file(&fs::read(&target)?)?.1 != bytes {
                let _ = fs::remove_file(&target);
                return Err(Error::Invalid(format!("could not verify the encrypted copy of {name}")));
            }
            moved.push((rel.clone(), sealed));
        }
        if let Some(p) = self.pages.get_mut(id) {
            relink(p, &moved);
        }
        let left = self.page_attachments(id);
        let plain: Vec<String> = plain.into_iter().filter(|f| !left.contains(f)).collect();
        if !moved.is_empty() {
            self.relinked.push(id.to_string());
            self.journal(|j| j.plain.extend(plain.iter().cloned()));
        }
        Ok(plain)
    }

    /// Pages whose attachment links changed while saving (an editor must forget its undo steps).
    pub fn take_relinked(&mut self) -> Vec<String> {
        std::mem::take(&mut self.relinked)
    }

    pub(super) fn drop_plain_originals(&mut self, plain: &[String], id: &str) {
        match &mut self.deferred {
            Some(put_off) => put_off.plain.extend_from_slice(plain),
            None if !plain.is_empty() => self.drop_unused(plain, id),
            None => {}
        }
    }

    fn open_sealed(&self, rel: &str) -> Result<(String, Vec<u8>)> {
        let (_, name, bytes) = self.open_keyed(&fs::read(self.confined_asset(rel)?)?)?;
        Ok((name, bytes))
    }

    /// The file a page names, refused when the path leads out of the workspace (a page may come
    /// from a synced folder: `/…`, `../…` or a symbolic link must not make an export read elsewhere).
    fn confined_asset(&self, rel: &str) -> Result<PathBuf> {
        crate::fsutil::confined(&self.root, rel)
            .ok_or_else(|| Error::Invalid(format!("file outside the workspace: {rel}")))
    }

    fn open_keyed(&self, data: &[u8]) -> Result<(VaultKey, String, Vec<u8>)> {
        // a key already derived from the same salt does: deriving it again would give the same
        let cached = self.keys().iter().find(|k| k.fits_file(data)).cloned();
        let open = self.pages.values().filter_map(|p| p.key.as_ref()).find(|k| k.fits_file(data)).cloned();
        let key = match cached.or(open) {
            Some(k) => k,
            None => {
                let pass = self.vault_pass.as_deref().ok_or_else(|| Error::Invalid("the vault is closed".into()))?;
                VaultKey::for_file(pass, data)?
            }
        };
        let (name, bytes) = key.open_file(data)?;
        Ok((key, name, bytes))
    }

    /// The content of an attachment, decrypted when it is an encrypted one. `rel` may also name
    /// the plain form of an encrypted file (`assets/x.png` for `assets/x.png.ncenc`).
    pub fn read_asset(&self, rel: &str) -> Result<Vec<u8>> {
        if rel.ends_with(FILE_SUFFIX) {
            return Ok(self.open_sealed(rel)?.1);
        }
        let path = self.confined_asset(rel)?;
        if !path.exists() && self.root.join(format!("{rel}{FILE_SUFFIX}")).exists() {
            return Ok(self.open_sealed(&format!("{rel}{FILE_SUFFIX}"))?.1);
        }
        Ok(fs::read(path)?)
    }

    /// The content of an encrypted attachment with the name it had before encryption.
    pub fn read_sealed_asset(&self, rel: &str) -> Result<(String, Vec<u8>)> {
        self.open_sealed(rel)
    }

    /// Forget the passphrase and close every encrypted page. Unsaved text must be saved first.
    pub fn lock_vault(&mut self) {
        self.vault_pass = None;
        self.keys().clear();
        for p in self.pages.values_mut().filter(|p| p.meta.encrypted) {
            if let Ok(text) = p.render() {
                p.cipher = crate::frontmatter::split(&text).1.to_string().into();
            }
            p.blocks.clear();
            p.key = None;
        }
        let ids: Vec<String> = self.pages.values().filter(|p| p.meta.encrypted).map(|p| p.meta.id.clone()).collect();
        for id in ids {
            self.reindex_doc(&DocId::Page(id));
        }
    }

    /// Workspace files that changed on disk since this process last read or
    /// wrote them (edits from iCloud Drive, the MCP server, an editor, git).
    pub fn external_changes(&self) -> Vec<PathBuf> {
        sync::diff_stamps(&self.stamps, &sync::scan_stamps(&self.root))
    }

    /// Like [`Self::external_changes`], without the files that were only touched: a sync tool that rewrites a
    /// page with the very text already in memory is not a change, so nothing reloads and the caret stays put.
    pub fn real_external_changes(&mut self) -> Vec<PathBuf> {
        let mut real = Vec::new();
        for path in self.external_changes() {
            let untouched = self.holds_known_text(&path);
            let same = untouched || path.exists() && self.doc_for_path(&path).is_some_and(|doc| {
                let mine = match &doc {
                    DocId::Page(id) => self.pages.get(id).filter(|p| !p.meta.encrypted).map(|p| p.render()),
                    DocId::Row(db, r) => self.dbs.get(db).and_then(|d| d.rows.get(r)).map(|r| r.render()),
                    DocId::Database(_) => None,
                };
                matches!((mine, fs::read_to_string(&path)), (Some(Ok(a)), Ok(b)) if a == crate::layout::from_disk(&b))
            });
            if same {
                self.remember_stamp(&path);
            } else {
                real.push(path);
            }
        }
        real
    }

    /// The document a workspace file belongs to (as currently loaded).
    pub fn doc_for_path(&self, path: &Path) -> Option<DocId> {
        for (id, p) in &self.pages {
            if p.path.as_deref() == Some(path) {
                return Some(DocId::Page(id.clone()));
            }
        }
        for (id, d) in &self.dbs {
            if path == d.dir.join("schema.json") {
                return Some(DocId::Database(id.clone()));
            }
            for (rid, r) in &d.rows {
                if r.path.as_deref() == Some(path) {
                    return Some(DocId::Row(id.clone(), rid.clone()));
                }
            }
        }
        None
    }

    /// The file of a page or row has changed on disk while the person has
    /// unsaved edits: merge both block by block (see [`blocks::merge_blocks`]).
    /// `base` is the version last read or written. Returns `true` when merged
    /// and saved, `false` when both sides changed the same block — then the
    /// local version is kept in a conflicted copy and the conflict recorded.
    pub fn merge_external(&mut self, doc: &DocId, base: &[Block]) -> Result<bool> {
        let (path, mine) = match doc {
            DocId::Page(id) => {
                let p = self.pages.get(id).ok_or_else(|| Error::NotFound(id.clone()))?;
                let on_disk = p.path.clone().filter(|p| p.exists());
                let theirs_encrypted =
                    on_disk.as_ref().and_then(|f| fs::read_to_string(f).ok()).is_some_and(|t| is_encrypted_file(&t));
                if p.meta.encrypted || theirs_encrypted {
                    // nothing to merge block by block: keep both
                    if let Some(path) = on_disk {
                        let mine_text = self.conflict_text(id, &path)?;
                        self.divert_to_conflict_copy(doc, &path, &mine_text)?;
                    } else {
                        self.save(doc)?;
                    }
                    return Ok(false);
                }
                let p = &self.pages[id];
                (p.path.clone(), p.blocks.clone())
            }
            DocId::Row(db, r) => {
                let row = self.dbs.get(db).and_then(|d| d.rows.get(r)).ok_or_else(|| Error::NotFound(r.clone()))?;
                (row.path.clone(), row.blocks.clone())
            }
            DocId::Database(_) => return Ok(true),
        };
        let Some(path) = path.filter(|p| p.exists()) else {
            self.save(doc)?;
            return Ok(true);
        };
        let text = fs::read_to_string(&path)?;
        let (theirs_blocks, merged) = match doc {
            DocId::Page(_) => {
                let t = Page::parse(&text, "")?;
                let m = blocks::merge_blocks(base, &mine, &t.blocks);
                if let (Some(m), DocId::Page(id)) = (&m, doc) {
                    let p = self.pages.get_mut(id).ok_or_else(|| Error::NotFound(id.clone()))?;
                    let title = p.meta.title.clone();
                    p.meta = PageMetaMerge::take(t.meta, &title);
                    p.blocks = m.clone();
                }
                (t.blocks.len(), m)
            }
            DocId::Row(db, r) => {
                let t = Row::parse(&text)?;
                let m = blocks::merge_blocks(base, &mine, &t.blocks);
                if let Some(m) = &m {
                    let row = self
                        .dbs
                        .get_mut(db)
                        .and_then(|d| d.rows.get_mut(r))
                        .ok_or_else(|| Error::NotFound(r.clone()))?;
                    let title = row.meta.title.clone();
                    row.meta = crate::database::RowMeta { title, ..t.meta };
                    row.blocks = m.clone();
                }
                (t.blocks.len(), m)
            }
            DocId::Database(_) => unreachable!(),
        };
        let _ = theirs_blocks;
        match merged {
            Some(_) => {
                self.remember_stamp(&path);
                self.save(doc)?;
                Ok(true)
            }
            None => {
                let mine_text = match doc {
                    DocId::Page(id) => self.pages[id].render()?,
                    DocId::Row(db, r) => self.dbs[db].rows[r].render()?,
                    DocId::Database(_) => unreachable!(),
                };
                self.divert_to_conflict_copy(doc, &path, &mine_text)?;
                Ok(false)
            }
        }
    }

    /// Reload when files changed on disk; returns the changed paths.
    pub fn sync_from_disk(&mut self) -> Result<Vec<PathBuf>> {
        let changed = self.external_changes();
        if !changed.is_empty() {
            self.reload()?;
        }
        Ok(changed)
    }

    /// Hint: the sync service the folder seems to be in (iCloud Drive, kDrive, Dropbox…).
    pub fn synced_folder(&self) -> Option<&'static str> {
        sync::synced_folder_kind(&self.root)
    }

    /// True when the folder is synced and is also a git repository (warned about in Settings).
    pub fn git_in_synced_folder(&self) -> bool {
        self.synced_folder().is_some() && sync::has_git(&self.root)
    }

    /// Whether the file still holds the text last read or written here.
    pub(crate) fn holds_known_text(&self, path: &Path) -> bool {
        fs::read_to_string(path).is_ok_and(|t| self.written.get(path) == Some(&text_fingerprint(&t)))
    }

    pub(crate) fn remember_stamp(&mut self, path: &Path) {
        if let Some(s) = FileStamp::of(path) {
            self.stamps.insert(path.to_path_buf(), s);
        }
        match fs::read_to_string(path) {
            Ok(text) => {
                self.written.insert(path.to_path_buf(), text_fingerprint(&text));
            }
            Err(_) => {
                self.written.remove(path);
            }
        }
    }

    pub(crate) fn forget_stamp(&mut self, path: &Path) {
        self.stamps.remove(path);
    }

    pub(crate) fn recorded_stamp(&self, path: &Path) -> Option<FileStamp> {
        self.stamps.get(path).copied()
    }

    pub(super) fn note_written(&mut self, path: &Path) {
        self.remember_stamp(path);
    }

    /// Write a document even if its file changed on disk (used once the
    /// person chose which version to keep).
    pub(crate) fn force_save(&mut self, doc: &DocId) -> Result<()> {
        match doc {
            DocId::Page(id) => self.write_page(id, true),
            DocId::Database(id) => self.write_schema(id, true),
            DocId::Row(db, r) => self.write_row(db, r, true),
        }
    }

    pub fn name(&self) -> String {
        let name = self.root.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "Workspace".into());
        // the folder is ASCII (NoteCraft); the name shown is the brand spelling
        if name.eq_ignore_ascii_case("notecraft") {
            "NøteCraft".to_string()
        } else {
            name
        }
    }

    pub(super) fn all_docs(&self) -> Vec<DocId> {
        let mut v: Vec<DocId> = self.pages.keys().map(|k| DocId::Page(k.clone())).collect();
        for (id, db) in &self.dbs {
            v.push(DocId::Database(id.clone()));
            for r in db.rows.keys() {
                v.push(DocId::Row(id.clone(), r.clone()));
            }
        }
        v
    }

    pub(super) fn index_doc(&self, doc: &DocId) -> IndexDoc {
        let (kind, body, links, updated) = match doc {
            DocId::Page(id) => {
                let p = &self.pages[id];
                if p.meta.encrypted {
                    // never put the text of an encrypted page in the search index
                    ("page", String::new(), vec![], p.meta.updated.clone())
                } else {
                    ("page", blocks::plain_text(&p.blocks), mentions_of(&p.blocks), p.meta.updated.clone())
                }
            }
            DocId::Database(id) => {
                let s = &self.dbs[id].schema;
                ("database", s.description.clone(), vec![], s.updated.clone())
            }
            DocId::Row(db, r) => {
                let d = &self.dbs[db];
                let row = &d.rows[r];
                let mut body = String::new();
                for p in &d.schema.properties {
                    if p.kind != PropKind::Title {
                        let v = self.display_value(db, row, p);
                        if !v.is_empty() {
                            body.push_str(&v);
                            body.push('\n');
                        }
                    }
                }
                body.push_str(&blocks::plain_text(&row.blocks));
                ("row", body, mentions_of(&row.blocks), row.meta.updated.clone())
            }
        };
        IndexDoc {
            key: doc.key(),
            kind: kind.into(),
            title: self.title(doc),
            icon: self.icon(doc),
            body,
            trashed: !self.is_live(doc),
            updated,
            links,
        }
    }

    pub(super) fn reindex_doc(&mut self, doc: &DocId) {
        if self.exists(doc) {
            let d = self.index_doc(doc);
            let _ = self.index.upsert(&d);
        } else {
            let _ = self.index.remove(&doc.key());
        }
    }
}

/// A short fingerprint of a file's text, to tell a rewrite from a mere touch.
pub(super) fn text_fingerprint(text: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut h);
    h.finish()
}

/// Point the links of a page at the new paths.
fn relink(p: &mut crate::page::Page, moves: &[(String, String)]) {
    // whole links only, the longest name first: `assets/a` must not touch `assets/a b.pdf`
    fn walk(text: &mut String, moves: &[(String, String)]) {
        let mut out = String::with_capacity(text.len());
        let mut done = 0;
        for (i, _) in text.match_indices("assets/") {
            if i < done || in_web_address(text, i) {
                continue;
            }
            let tail = text[i..].split(['\n', '\r']).next().unwrap_or_default();
            let mut ends: Vec<usize> =
                tail.char_indices().map(|(n, _)| n).filter(|n| ends_link(&tail[*n..])).chain([tail.len()]).collect();
            ends.sort_unstable_by(|a, b| b.cmp(a));
            // however the name is written: as it is, with `%20`, accents or signs percent encoded
            let found = ends.into_iter().find_map(|n| {
                let written = tail[..n].trim_end();
                let plain = percent_decode(written);
                moves.iter().find(|(from, _)| from == written || *from == plain).map(|m| (written.len(), m))
            });
            let Some((len, (_, to))) = found else { continue };
            let (mut start, mut end) = (i, i + len);
            let bracketed = text[..start].ends_with('<') && text[end..].starts_with('>');
            if bracketed {
                (start, end) = (start - 1, end + 1);
            }
            out.push_str(&text[done..start]);
            // a link is written the way the editor writes it, a mention stays bare
            if bracketed || text[..start].ends_with("](") {
                out.push_str(&blocks::link_target(to));
            } else {
                out.push_str(to);
            }
            done = end;
        }
        out.push_str(&text[done..]);
        *text = out;
    }
    if moves.is_empty() {
        return;
    }
    // through Markdown, so that every kind of link (image, file, table cell, caption) follows
    let ids: Vec<_> = p.blocks.iter().map(|b| b.id).collect();
    let mut md = blocks::to_markdown(&p.blocks);
    walk(&mut md, moves);
    let mut new = blocks::from_markdown(&md);
    for (b, id) in new.iter_mut().zip(ids) {
        b.id = id;
    }
    p.blocks = new;
    for (from, to) in moves {
        if &p.meta.cover == from || &percent_decode(&p.meta.cover) == from {
            p.meta.cover = to.clone();
        }
    }
}
