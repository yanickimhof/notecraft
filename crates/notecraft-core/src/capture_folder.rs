//! A folder where another device drops small text files, each one a task to be made. The folder is
//! usually synced by a cloud service, so a file may arrive in pieces, and nothing in it is trusted:
//! only plain `.txt` and `.md` files directly inside are read, never through a link, and never past
//! [`MAX_BYTES`]. A file that was used is moved to [`DONE_DIR`]; nothing is ever deleted.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{Error, ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

/// The subfolder the used files go to.
pub const DONE_DIR: &str = "done";
/// A note typed on a phone is far smaller than this.
pub const MAX_BYTES: u64 = 64 * 1024;
/// How long a file must stay unchanged before it is read: a sync may still be writing it.
pub const SETTLE: Duration = Duration::from_secs(3);
/// Files taken in one pass; the rest wait for the next.
const BATCH: usize = 50;
/// Entries looked at in one pass.
const MAX_ENTRIES: usize = 20_000;
/// Longest title of a card; the rest of a longer first line goes to the notes.
const MAX_TITLE: usize = 500;

/// A file ready to become a task.
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub path: PathBuf,
    bytes: Vec<u8>,
    pub title: String,
    /// The further lines.
    pub notes: String,
}

#[derive(Debug, Default)]
pub struct Scan {
    pub ready: Vec<Found>,
    /// Names of files left where they are because they are too large or not text; said once.
    pub refused: Vec<String>,
}

/// What was seen so far, kept from one pass to the next.
#[derive(Debug, Default)]
pub struct Watch {
    seen: HashMap<PathBuf, (u64, SystemTime, Instant)>,
    refused: HashSet<(PathBuf, u64, SystemTime)>,
}

impl Watch {
    /// Look at `folder`. Files last changed before `since` were there before it was chosen and are
    /// left alone.
    pub fn scan(&mut self, folder: &Path, since: SystemTime, now: Instant) -> Scan {
        let mut out = Scan::default();
        let Ok(entries) = fs::read_dir(folder) else { return out };
        let mut paths: Vec<PathBuf> =
            entries.take(MAX_ENTRIES).flatten().map(|e| e.path()).filter(|p| is_note(p)).collect();
        paths.sort();
        let present: HashSet<&PathBuf> = paths.iter().collect();
        self.seen.retain(|p, _| present.contains(p));
        for path in &paths {
            if out.ready.len() >= BATCH {
                break;
            }
            let Some((len, modified)) = plain_file(path) else { continue };
            // an empty file is one whose content has not arrived yet
            if modified < since || len == 0 {
                continue;
            }
            if len > MAX_BYTES {
                self.refuse(path, len, modified, &mut out);
                continue;
            }
            match self.seen.get(path) {
                Some((l, m, first)) if (*l, *m) == (len, modified) => {
                    if now.saturating_duration_since(*first) < SETTLE {
                        continue;
                    }
                }
                _ => {
                    self.seen.insert(path.clone(), (len, modified, now));
                    continue;
                }
            }
            // not there yet (a file still in the cloud, no network): tried again later
            let Ok(bytes) = read_capped(path) else { continue };
            if bytes.len() as u64 != len || plain_file(path) != Some((len, modified)) {
                continue;
            }
            match entry(&bytes) {
                Some((title, notes)) => out.ready.push(Found { path: path.clone(), bytes, title, notes }),
                None => self.refuse(path, len, modified, &mut out),
            }
        }
        out
    }

    fn refuse(&mut self, path: &Path, len: u64, modified: SystemTime, out: &mut Scan) {
        if self.refused.insert((path.to_path_buf(), len, modified)) {
            out.refused.push(path.file_name().unwrap_or_default().to_string_lossy().into_owned());
        }
    }
}

/// `.txt` or `.md`, not hidden (which also leaves out the `.name.icloud` placeholders).
fn is_note(path: &Path) -> bool {
    let hidden = path.file_name().is_none_or(|n| n.to_string_lossy().starts_with(['.', '~']));
    let known = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("txt") || e.eq_ignore_ascii_case("md"));
    !hidden && known
}

/// Size and date of a regular file; `None` for a link, a folder, a pipe.
fn plain_file(path: &Path) -> Option<(u64, SystemTime)> {
    let m = fs::symlink_metadata(path).ok()?;
    if !m.is_file() {
        return None;
    }
    Some((m.len(), m.modified().ok()?))
}

fn read_capped(path: &Path) -> std::io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    fs::File::open(path)?.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// The title and the notes a file says; `None` when it holds no text.
pub fn entry(bytes: &[u8]) -> Option<(String, String)> {
    if bytes.contains(&0) {
        return None;
    }
    let text = String::from_utf8_lossy(bytes);
    let text: String = text
        .trim_start_matches('\u{feff}')
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
        .collect();
    let mut lines = text.lines().skip_while(|l| l.trim().is_empty());
    let first = lines.next()?.trim();
    // "# Title" and "- [ ] Title" of a Markdown file
    let first = ["- [ ] ", "- ", "# ", "## ", "### "].iter().find_map(|m| first.strip_prefix(m)).unwrap_or(first);
    let title: String = first.chars().take(MAX_TITLE).collect();
    let over: String = first.chars().skip(MAX_TITLE).collect();
    let rest = lines.collect::<Vec<_>>().join("\n");
    let notes = [over.trim(), rest.trim_matches('\n')].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>();
    let title = title.trim().to_string();
    (!title.is_empty()).then(|| (title, notes.join("\n")))
}

/// A file moved to the done folder, before its task is made.
#[derive(Debug)]
pub struct Claimed {
    from: PathBuf,
    to: PathBuf,
    /// The done folder already held this very file under this name: a sync brought it back.
    pub repeated: bool,
}

impl Claimed {
    /// Put the file back where it was: its task could not be made.
    pub fn undo(&self) -> std::io::Result<()> {
        if self.from.symlink_metadata().is_ok() {
            return Ok(()); // something new has that name: the file stays in the done folder
        }
        fs::rename(&self.to, &self.from)
    }
}

/// Move a file that was read to the done folder. Moving first means that a failure leaves no task
/// behind to be made a second time. Refused when the file changed since it was read.
pub fn claim(found: &Found) -> std::io::Result<Claimed> {
    let changed = || Error::other("the file changed after it was read");
    if plain_file(&found.path).is_none() || read_capped(&found.path)? != found.bytes {
        return Err(changed());
    }
    let (Some(folder), Some(name)) = (found.path.parent(), found.path.file_name()) else { return Err(changed()) };
    let done = folder.join(DONE_DIR);
    match fs::symlink_metadata(&done) {
        Ok(m) if m.is_dir() => {}
        Ok(_) => return Err(Error::new(ErrorKind::InvalidInput, "\"done\" is not a folder")),
        Err(_) => fs::create_dir(&done)?,
    }
    let same = done.join(name);
    let repeated = plain_file(&same).is_some() && read_capped(&same).is_ok_and(|b| b == found.bytes);
    let stem = found.path.file_stem().unwrap_or_default().to_string_lossy();
    let ext = found.path.extension().unwrap_or_default().to_string_lossy();
    let to = crate::fsutil::unique_path(&done, &stem, &format!(".{ext}"));
    fs::rename(&found.path, &to)?;
    Ok(Claimed { from: found.path.clone(), to, repeated })
}

/// Whether `folder` is inside the notes folder or holds it: its files would then be taken for tasks.
pub fn overlaps(folder: &Path, notes: &Path) -> bool {
    // A folder not yet created is resolved through its nearest existing parent, so that a link on
    // the way (`/var` on a Mac) does not make the two paths look unrelated.
    let real = |p: &Path| {
        p.ancestors()
            .find_map(|a| Some(a.canonicalize().ok()?.join(p.strip_prefix(a).ok()?)))
            .unwrap_or_else(|| p.to_path_buf())
    };
    let (folder, notes) = (real(folder), real(notes));
    folder.starts_with(&notes) || notes.starts_with(&folder)
}

#[cfg(test)]
mod tests {
    use super::*;

    const EPOCH: SystemTime = SystemTime::UNIX_EPOCH;

    /// Two passes, far enough apart for the files to count as settled.
    fn settled(watch: &mut Watch, dir: &Path) -> Scan {
        let now = Instant::now();
        let first = watch.scan(dir, EPOCH, now);
        assert!(first.ready.is_empty(), "never on first sight");
        let mut second = watch.scan(dir, EPOCH, now + SETTLE);
        second.refused.extend(first.refused);
        second
    }

    #[test]
    fn a_settled_file_is_read_and_moved_to_done() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("a.txt"), "\u{feff}\r\n# Buy bread tomorrow\r\nat the corner\r\n").unwrap();
        let mut watch = Watch::default();
        let scan = settled(&mut watch, dir.path());
        let found = &scan.ready[0];
        assert_eq!((found.title.as_str(), found.notes.as_str()), ("Buy bread tomorrow", "at the corner"));
        let claimed = claim(found).unwrap();
        assert!(!claimed.repeated);
        assert!(!found.path.exists() && dir.path().join("done/a.txt").exists());
        claimed.undo().unwrap();
        assert!(found.path.exists());
        claim(found).unwrap();
        // the same file brought back by a sync is kept, and known
        fs::write(&found.path, &found.bytes).unwrap();
        assert!(claim(found).unwrap().repeated);
        assert!(dir.path().join("done/a 2.txt").exists());
    }

    #[test]
    fn hostile_or_unfinished_files_are_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        fs::write(outside.path().join("secret.txt"), "secret").unwrap();
        for (name, body) in [
            (".a.txt.icloud", b"placeholder".to_vec()),
            (".hidden.txt", b"x".to_vec()),
            ("empty.txt", Vec::new()),
            ("huge.txt", vec![b'a'; MAX_BYTES as usize + 1]),
            ("binary.txt", vec![b'a', 0, b'b']),
            ("blank.md", b" \n\n".to_vec()),
            ("photo.jpg", b"x".to_vec()),
        ] {
            fs::write(dir.path().join(name), body).unwrap();
        }
        fs::create_dir(dir.path().join("folder.txt")).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(outside.path().join("secret.txt"), dir.path().join("link.txt")).unwrap();
        let mut watch = Watch::default();
        let mut scan = settled(&mut watch, dir.path());
        assert!(scan.ready.is_empty(), "{:?}", scan.ready);
        scan.refused.sort();
        assert_eq!(scan.refused, ["binary.txt", "blank.md", "huge.txt"]);
        assert!(watch.scan(dir.path(), EPOCH, Instant::now()).refused.is_empty(), "said once");
    }

    #[test]
    fn a_growing_file_waits_and_older_files_are_not_taken() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.txt");
        fs::write(&path, "Call").unwrap();
        let mut watch = Watch::default();
        let now = Instant::now();
        watch.scan(dir.path(), EPOCH, now);
        fs::write(&path, "Call the office").unwrap();
        assert!(watch.scan(dir.path(), EPOCH, now + SETTLE).ready.is_empty());
        let found = watch.scan(dir.path(), EPOCH, now + SETTLE + SETTLE).ready.remove(0);
        fs::write(&path, "Call the office now").unwrap();
        assert!(claim(&found).is_err(), "changed since read");
        let later = SystemTime::now() + Duration::from_secs(3600);
        assert!(Watch::default().scan(dir.path(), later, now).ready.is_empty());
        assert!(Watch::default().scan(dir.path(), later, now + SETTLE).ready.is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn a_done_link_is_not_followed() {
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("a.txt"), "x").unwrap();
        std::os::unix::fs::symlink(outside.path(), dir.path().join(DONE_DIR)).unwrap();
        let found = settled(&mut Watch::default(), dir.path()).ready.remove(0);
        assert!(claim(&found).is_err());
        assert!(found.path.exists());
    }

    #[test]
    fn long_first_lines_and_the_notes_folder() {
        let long = "é".repeat(MAX_TITLE + 10);
        let (title, notes) = entry(long.as_bytes()).unwrap();
        assert_eq!((title.chars().count(), notes.chars().count()), (MAX_TITLE, 10));
        let dir = tempfile::tempdir().unwrap();
        assert!(overlaps(dir.path(), dir.path()));
        assert!(overlaps(&dir.path().join("pages"), dir.path()));
        assert!(!overlaps(&dir.path().join("a"), &dir.path().join("b")));
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_not_yet_created_is_seen_through_a_link() {
        let dir = tempfile::tempdir().unwrap();
        let notes = dir.path().join("notes");
        fs::create_dir(&notes).unwrap();
        std::os::unix::fs::symlink(&notes, dir.path().join("link")).unwrap();
        assert!(overlaps(&dir.path().join("link/pages"), &notes));
    }
}
