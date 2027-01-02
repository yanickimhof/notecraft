//! File helpers: atomic writes, slugs, safe file names.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

/// Write `bytes` to `path` atomically: write a temp file in the same folder,
/// flush it to disk, then rename it over the target. A crash never leaves a
/// half-written file behind.
pub fn atomic_write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(dir)?;
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "file".into());
    let tmp = dir.join(format!(".{name}.{}.tmp", crate::ids::new_id()));
    {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }
    match fs::rename(&tmp, path) {
        Ok(()) => Ok(()),
        Err(e) => {
            let _ = fs::remove_file(&tmp);
            Err(e)
        }
    }
}

/// Chunk size for copying attachments: 1 MiB at a time.
pub const COPY_CHUNK: usize = 1_048_576;

/// Copy an attachment the careful way: refuse symbolic
/// links (it opens with O_NOFOLLOW) and anything that is not a regular file,
/// copy in 1 MiB chunks, and refuse the result if the file changed while it
/// was being read ("file changed after inspection"). Atomic: temp file, then rename.
pub fn copy_file_checked(src: &Path, dest: &Path) -> std::io::Result<u64> {
    use std::io::{Error, ErrorKind, Read};
    let meta = fs::symlink_metadata(src)?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err(Error::new(ErrorKind::InvalidInput, "path is not a regular file"));
    }
    let size = meta.len();
    let dir = dest.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(dir)?;
    let name = dest.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "file".into());
    let tmp = dir.join(format!(".{name}.{}.tmp", crate::ids::new_id()));
    let result = (|| -> std::io::Result<u64> {
        let mut input = fs::File::open(src)?;
        let mut out = fs::File::create(&tmp)?;
        let mut buf = vec![0u8; COPY_CHUNK];
        let mut total = 0u64;
        loop {
            let n = input.read(&mut buf)?;
            if n == 0 {
                break;
            }
            out.write_all(&buf[..n])?;
            total += n as u64;
        }
        out.sync_all()?;
        let after = fs::metadata(src)?.len();
        if total != size || after != size {
            return Err(Error::other("file changed after inspection"));
        }
        Ok(total)
    })();
    match result {
        Ok(n) => {
            fs::rename(&tmp, dest)?;
            Ok(n)
        }
        Err(e) => {
            let _ = fs::remove_file(&tmp);
            Err(e)
        }
    }
}

/// MIME type by extension, a short list; anything else is binary.
pub fn mime_type(path: &Path) -> &'static str {
    match path.extension().map(|e| e.to_string_lossy().to_lowercase()).as_deref() {
        Some("csv") => "text/csv",
        Some("html") => "text/html",
        Some("json") => "application/json",
        Some("md") => "text/markdown",
        Some("pdf") => "application/pdf",
        Some("png") => "image/png",
        Some("txt") => "text/plain",
        _ => "application/octet-stream",
    }
}

/// Lowercase ASCII slug for file names: `Ma Page à moi!` → `ma-page-a-moi`.
pub fn slugify(title: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for c in title.chars() {
        let c = fold_accent(c);
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
            dash = false;
        } else if !dash && !out.is_empty() {
            out.push('-');
            dash = true;
        }
        if out.len() >= 48 {
            break;
        }
    }
    let out = out.trim_end_matches('-').to_string();
    if out.is_empty() {
        "untitled".into()
    } else {
        out
    }
}

fn fold_accent(c: char) -> char {
    match c {
        'à' | 'á' | 'â' | 'ä' | 'ã' | 'å' | 'À' | 'Á' | 'Â' | 'Ä' | 'Ã' | 'Å' => 'a',
        'ç' | 'Ç' => 'c',
        'è' | 'é' | 'ê' | 'ë' | 'È' | 'É' | 'Ê' | 'Ë' => 'e',
        'ì' | 'í' | 'î' | 'ï' | 'Ì' | 'Í' | 'Î' | 'Ï' => 'i',
        'ñ' | 'Ñ' => 'n',
        'ò' | 'ó' | 'ô' | 'ö' | 'õ' | 'Ò' | 'Ó' | 'Ô' | 'Ö' | 'Õ' => 'o',
        'ù' | 'ú' | 'û' | 'ü' | 'Ù' | 'Ú' | 'Û' | 'Ü' => 'u',
        'ÿ' | 'ý' | 'Ý' => 'y',
        other => other,
    }
}

/// A file name that is safe on macOS, Windows and Linux, keeping readable
/// characters (used for exports, where titles become file names).
pub fn safe_file_name(title: &str) -> String {
    let cleaned: String = title
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '-',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    let t = cleaned.trim().trim_matches('.').trim();
    if t.is_empty() {
        "Untitled".into()
    } else {
        t.chars().take(100).collect()
    }
}

/// Do both paths lead to the same existing file or folder? (Two spellings of one
/// name, on a file system that ignores case, for instance.)
pub fn same_file(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        matches!((fs::metadata(a), fs::metadata(b)), (Ok(x), Ok(y)) if x.dev() == y.dev() && x.ino() == y.ino())
    }
    #[cfg(not(unix))]
    {
        matches!((fs::canonicalize(a), fs::canonicalize(b)), (Ok(x), Ok(y)) if x == y)
    }
}

/// Pick a path in `dir` named `stem.ext`, adding ` 2`, ` 3`… if it exists.
pub fn unique_path(dir: &Path, stem: &str, ext: &str) -> PathBuf {
    let make = |n: usize| {
        let name = if n == 1 { format!("{stem}{ext}") } else { format!("{stem} {n}{ext}") };
        dir.join(name)
    };
    let mut n = 1;
    loop {
        let p = make(n);
        if !p.exists() {
            return p;
        }
        n += 1;
    }
}

/// Relative path from the workspace root using forward slashes (git-friendly).
pub fn rel_string(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .components()
        .map(|c| c.as_os_str().to_string_lossy().to_string())
        .collect::<Vec<_>>()
        .join("/")
}

/// `%20` and the like turned back into text; anything malformed is kept as written.
pub(crate) fn percent_decode(s: &str) -> String {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slug_folds_accents_and_symbols() {
        assert_eq!(slugify("Ma Page à moi!"), "ma-page-a-moi");
        assert_eq!(slugify("   "), "untitled");
        assert_eq!(slugify("Été 2026 — notes"), "ete-2026-notes");
    }

    #[test]
    fn atomic_write_replaces_content() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a/b.txt");
        atomic_write(&p, b"one").unwrap();
        atomic_write(&p, b"two").unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "two");
        // no temp files left behind
        let n = std::fs::read_dir(p.parent().unwrap()).unwrap().count();
        assert_eq!(n, 1);
    }

    #[test]
    #[cfg(unix)]
    fn a_write_that_cannot_start_keeps_the_old_file() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("pages");
        let p = folder.join("page.md");
        atomic_write(&p, b"saved text").unwrap();
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o555)).unwrap();
        // the temp file cannot be created (an administrator could still write: then nothing to test)
        let can_write = std::fs::File::create(folder.join("probe")).is_ok();
        let r = atomic_write(&p, b"new text");
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o755)).unwrap();
        if can_write {
            return;
        }
        assert!(r.is_err());
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "saved text");
        let names: Vec<_> = std::fs::read_dir(&folder).unwrap().flatten().map(|e| e.file_name()).collect();
        assert_eq!(names, vec![std::ffi::OsString::from("page.md")], "no temp file left behind");
    }

    #[test]
    fn a_rename_that_fails_keeps_the_target_and_removes_the_temp_file() {
        let dir = tempfile::tempdir().unwrap();
        // the target is a folder with something in it: writing over it must fail without harm
        let target = dir.path().join("page.md");
        std::fs::create_dir(&target).unwrap();
        std::fs::write(target.join("inside.txt"), b"kept").unwrap();
        assert!(atomic_write(&target, b"new text").is_err());
        assert!(target.is_dir());
        assert_eq!(std::fs::read_to_string(target.join("inside.txt")).unwrap(), "kept");
        let names: Vec<_> = std::fs::read_dir(dir.path()).unwrap().flatten().map(|e| e.file_name()).collect();
        assert_eq!(names, vec![std::ffi::OsString::from("page.md")], "no temp file left behind");
    }

    #[test]
    fn a_folder_that_cannot_be_made_is_an_error_not_a_lost_write() {
        let dir = tempfile::tempdir().unwrap();
        let blocker = dir.path().join("pages");
        std::fs::write(&blocker, b"a file where a folder should be").unwrap();
        assert!(atomic_write(&blocker.join("page.md"), b"text").is_err());
        assert_eq!(std::fs::read_to_string(&blocker).unwrap(), "a file where a folder should be");
    }

    #[test]
    fn checked_copy_refuses_links_and_folders() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("a.bin");
        std::fs::write(&src, vec![7u8; COPY_CHUNK + 10]).unwrap();
        let n = copy_file_checked(&src, &dir.path().join("out/a.bin")).unwrap();
        assert_eq!(n, (COPY_CHUNK + 10) as u64);
        assert!(copy_file_checked(dir.path(), &dir.path().join("x")).is_err(), "a folder is not a regular file");
        #[cfg(unix)]
        {
            let link = dir.path().join("link.bin");
            std::os::unix::fs::symlink(&src, &link).unwrap();
            let e = copy_file_checked(&link, &dir.path().join("y")).unwrap_err();
            assert!(e.to_string().contains("not a regular file"));
        }
        assert_eq!(mime_type(Path::new("x/notes.MD")), "text/markdown");
        assert_eq!(mime_type(Path::new("photo.jpg")), "application/octet-stream");
    }

    #[test]
    fn safe_names() {
        assert_eq!(safe_file_name("a/b:c"), "a-b-c");
        assert_eq!(safe_file_name(""), "Untitled");
    }

    #[test]
    fn unique_paths_count_up() {
        let dir = tempfile::tempdir().unwrap();
        let a = unique_path(dir.path(), "x", ".md");
        std::fs::write(&a, "").unwrap();
        let b = unique_path(dir.path(), "x", ".md");
        assert!(b.ends_with("x 2.md"));
    }
}

/// `root/rel` when a path read from a file (a page, a manifest, an export, an archive) stays below
/// `root`; `None` otherwise. This is the one check for such paths: an empty, absolute or drive path, a
/// `..`, and a symbolic link (or junction) anywhere below `root`, even one that points inside, are all
/// refused. Backslashes count as separators on every platform, and on Windows a `:` is refused (drive,
/// alternate data stream). The path need not exist yet: callers that read check that it is a file.
pub fn confined(root: &Path, rel: &str) -> Option<PathBuf> {
    use std::path::Component;
    let rel = rel.replace('\\', "/");
    let path = Path::new(&rel);
    // an empty part (`a//b`) would hide a root once the path is put after a folder name
    let plain = !rel.is_empty()
        && !rel.contains("//")
        && !path.has_root()
        && path.components().all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
        && !(cfg!(windows) && rel.contains(':'));
    if !plain {
        return None;
    }
    let mut at = root.to_path_buf();
    for c in path.components() {
        at.push(c);
        match fs::symlink_metadata(&at) {
            Ok(m) if m.file_type().is_symlink() => return None,
            Ok(_) => {}
            Err(_) => break, // nothing further exists yet
        }
    }
    Some(root.join(path))
}

/// [`confined`] for a path that must name an existing regular file.
pub fn confined_file(root: &Path, rel: &str) -> Option<PathBuf> {
    confined(root, rel).filter(|p| p.is_file())
}

#[cfg(test)]
mod confined_tests {
    use super::*;

    #[test]
    fn only_paths_inside_the_root_are_named() {
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("assets/sub")).unwrap();
        fs::write(dir.path().join("assets/a.png"), b"x").unwrap();
        fs::write(dir.path().join("assets/sub/b.png"), b"x").unwrap();
        fs::write(outside.path().join("secret.png"), b"x").unwrap();
        assert_eq!(confined_file(dir.path(), "assets/a.png"), Some(dir.path().join("assets/a.png")));
        assert!(confined_file(dir.path(), "./assets/sub/b.png").is_some(), "sub-folders are fine");
        assert!(confined_file(dir.path(), "assets\\sub\\b.png").is_some(), "backslashes are separators");
        assert!(confined_file(dir.path(), "assets/missing.png").is_none());
        assert!(confined(dir.path(), "assets/missing.png").is_some(), "a path to write need not exist");
        assert!(confined_file(dir.path(), "assets").is_none(), "a folder is not a file");
        for bad in [
            "",
            "../x.png",
            "assets/../../x.png",
            "/etc/passwd",
            "assets//etc/passwd",
            "\\etc\\passwd",
            "assets/..\\..\\x",
        ] {
            assert!(confined(dir.path(), bad).is_none(), "{bad:?} accepted");
        }
        assert!(confined(dir.path(), outside.path().join("secret.png").to_str().unwrap()).is_none());
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            symlink(outside.path().join("secret.png"), dir.path().join("assets/link.png")).unwrap();
            symlink(outside.path(), dir.path().join("linked")).unwrap();
            symlink(dir.path().join("assets/a.png"), dir.path().join("assets/inner.png")).unwrap();
            assert!(confined(dir.path(), "assets/link.png").is_none(), "a link leading out is refused");
            assert!(confined(dir.path(), "linked/secret.png").is_none(), "a linked folder is refused");
            assert!(confined(dir.path(), "linked/new.png").is_none(), "even for a file still to write");
            assert!(confined(dir.path(), "assets/inner.png").is_none(), "a link inside is refused too");
        }
    }

    #[test]
    fn a_percent_sign_before_an_accent_is_kept_as_written() {
        assert_eq!(percent_decode("img%a\u{e9}.png"), "img%a\u{e9}.png");
        assert_eq!(percent_decode("a%20b%"), "a b%");
        assert_eq!(percent_decode("fin%41"), "finA");
    }
}
