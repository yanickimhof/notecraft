//! Where NoteCraft keeps the files that belong to this computer and not to a workspace
//! (speech models, model catalog).

use std::path::PathBuf;

/// - macOS: `~/Library/Application Support/NoteCraft`;
/// - Windows: `%LOCALAPPDATA%\NoteCraft`;
/// - elsewhere: `~/.local/share/NoteCraft`.
pub fn data_dir() -> PathBuf {
    let home = std::env::home_dir().unwrap_or_else(std::env::temp_dir);
    if cfg!(target_os = "macos") {
        home.join("Library").join("Application Support").join("NoteCraft")
    } else if cfg!(target_os = "windows") {
        std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join("AppData").join("Local"))
            .join("NoteCraft")
    } else {
        home.join(".local").join("share").join("NoteCraft")
    }
}
