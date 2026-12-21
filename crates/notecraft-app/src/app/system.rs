//! Opening links and files, trash helpers.

use super::*;

/// Open a URL or file with the system's default app (only when the person clicks).
/// True when `target` is safe to hand to the system: a web, mail or phone link, the macOS settings
/// panes this app points to, or an absolute file path. Other schemes (`file:`, `smb:`, custom
/// application links) and anything starting with `-` are refused, so a link inside a page can never
/// launch another program or be read as an option.
pub fn is_openable(target: &str) -> bool {
    let t = target.trim();
    if t.is_empty() || t.starts_with('-') || t.contains('\n') || t.contains('\0') {
        return false;
    }
    match t.split_once(':') {
        Some((scheme, _))
            if scheme.len() > 1 && scheme.chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c)) =>
        {
            matches!(
                scheme.to_ascii_lowercase().as_str(),
                "http" | "https" | "mailto" | "tel" | "x-apple.systempreferences"
            )
        }
        // Windows: a network path would send the sign-in to that server; `run.exe.` and `run.exe::$DATA`
        // both start `run.exe`
        _ if cfg!(windows)
            && (t.starts_with(r"\\") || t.starts_with("//") || t.ends_with('.') || t.matches(':').count() > 1) =>
        {
            false
        }
        _ => Path::new(t).is_absolute() && !runs_a_program(Path::new(t)),
    }
}

/// Whether opening this file would start a program (an application, a script, an installer, an
/// executable) instead of showing a document. A link in a page must never do that.
pub(super) fn runs_a_program(path: &Path) -> bool {
    const PROGRAMS: [&str; 47] = [
        "app",
        "command",
        "sh",
        "bash",
        "zsh",
        "csh",
        "ksh",
        "tool",
        "terminal",
        "scpt",
        "scptd",
        "applescript",
        "workflow",
        "action",
        "wflow",
        "pkg",
        "mpkg",
        "dmg",
        "jar",
        "exe",
        "bat",
        "cmd",
        "com",
        "msi",
        "plugin",
        "prefpane",
        "saver",
        "webloc",
        "inetloc",
        "fileloc",
        "url",
        "osax",
        // Windows
        "scr",
        "pif",
        "cpl",
        "msc",
        "msp",
        "ps1",
        "vbs",
        "vbe",
        "js",
        "jse",
        "wsf",
        "wsh",
        "hta",
        "lnk",
        "reg",
    ];
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    if PROGRAMS.contains(&ext.as_str()) {
        return true;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(m) = std::fs::metadata(path) {
            return m.is_file() && m.permissions().mode() & 0o111 != 0;
        }
    }
    false
}

/// Open a file named by a page or a database cell, only when it lies inside the workspace: the name
/// comes from a file that may have been synced in, so an absolute path, a `..` or a symbolic link
/// could otherwise open any file or program on the Mac.
pub fn open_workspace_file(root: &std::path::Path, rel: &str) {
    if let Some(p) = workspace_file(root, rel) {
        open_external(&p.display().to_string());
    }
}

/// The file [`open_workspace_file`] would open.
pub fn workspace_file(root: &std::path::Path, rel: &str) -> Option<std::path::PathBuf> {
    notecraft_core::fsutil::confined_file(root, rel)
}

/// Open a link or file with the system's default program (see [`is_openable`]).
pub fn open_external(target: &str) {
    if !is_openable(target) {
        return;
    }
    #[cfg(target_os = "macos")]
    let r = std::process::Command::new("open").arg(target).spawn();
    #[cfg(target_os = "windows")]
    // the shell's own handler: `explorer` loses the query of a web or mail address
    let r = std::process::Command::new("rundll32").args(["url.dll,FileProtocolHandler", target]).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let r = std::process::Command::new("xdg-open").arg(target).spawn();
    let _ = r;
}

/// Show a file in Finder / Explorer.
/// The home folder, Desktop, Documents and the like are not workspaces: NoteCraft would fill them with its folders.
pub fn is_too_broad(path: &Path) -> bool {
    let Some(home) = std::env::home_dir() else { return false };
    let home = home.canonicalize().unwrap_or(home);
    let path = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    path == home || ["Desktop", "Documents", "Downloads"].iter().any(|d| path == home.join(d))
}

/// Move a folder into `~/.Trash`, so it can still be put back from there.
pub(super) fn move_to_trash(path: &Path) -> std::io::Result<()> {
    let home = std::env::home_dir().ok_or_else(|| std::io::Error::other("no home folder"))?;
    // Windows has no folder to move into for its Recycle Bin: NoteCraft keeps its own, in the profile
    let trash = home.join(".Trash");
    if cfg!(windows) {
        std::fs::create_dir_all(&trash)?;
    }
    move_into(path, &trash)
}

/// Move `path` into the folder `dir`; a clash in names gets a number (the time in seconds).
pub(super) fn move_into(path: &Path, dir: &Path) -> std::io::Result<()> {
    let name = path.file_name().ok_or_else(|| std::io::Error::other("no folder name"))?.to_os_string();
    let mut dest = dir.join(&name);
    if dest.exists() {
        let secs =
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or_default();
        dest = dir.join(format!("{} {secs}", name.to_string_lossy()));
    }
    std::fs::rename(path, dest)
}

pub fn reveal(path: &Path) {
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("open").arg("-R").arg(path).spawn();
    #[cfg(windows)]
    let _ = std::process::Command::new("explorer").arg(format!("/select,{}", path.display())).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    open_external(&path.parent().unwrap_or(path).display().to_string());
}

pub fn is_image(path: &Path) -> bool {
    matches!(
        path.extension().map(|e| e.to_string_lossy().to_lowercase()).as_deref(),
        Some("png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp")
    )
}

#[cfg(test)]
mod workspace_file_tests {
    use super::workspace_file;

    #[test]
    fn only_files_inside_the_workspace_are_opened() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("notes");
        std::fs::create_dir_all(root.join("assets")).unwrap();
        std::fs::write(root.join("assets/report.pdf"), b"pdf").unwrap();
        std::fs::write(dir.path().join("Tool.command"), b"#!/bin/sh").unwrap();
        assert!(workspace_file(&root, "assets/report.pdf").is_some());
        for bad in ["/System/Applications/Calculator.app", "../Tool.command", "assets/../../Tool.command", "assets"] {
            assert!(workspace_file(&root, bad).is_none(), "{bad} would be opened");
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(dir.path().join("Tool.command"), root.join("assets/run.pdf")).unwrap();
            assert!(workspace_file(&root, "assets/run.pdf").is_none(), "a link is not followed");
        }
    }
}
