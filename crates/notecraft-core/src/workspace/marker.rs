//! `.notecraft/format`: the format of the whole workspace, checked before anything is loaded.
//!
//! Files carry their own `format:`, but a later layout may keep the top level files untouched and put
//! the new content where an older version does not look. The marker says so on its own.

use std::fs;
use std::path::{Path, PathBuf};

fn path(root: &Path) -> PathBuf {
    root.join(".notecraft").join("format")
}

/// The format written in the marker; `None` without a readable marker.
pub(crate) fn read(root: &Path) -> Option<u32> {
    fs::read_to_string(path(root)).ok()?.trim().parse().ok()
}

/// The format of the marker when this version does not know it.
pub(crate) fn newer(root: &Path) -> Option<u32> {
    read(root).filter(|f| *f > crate::FORMAT_VERSION)
}

/// Record that the workspace is in the current format. A newer marker is never lowered.
pub(super) fn write(root: &Path) -> std::io::Result<()> {
    if read(root).is_some_and(|f| f >= crate::FORMAT_VERSION) {
        return Ok(());
    }
    let file = path(root);
    if let Some(dir) = file.parent() {
        fs::create_dir_all(dir)?;
    }
    fs::write(file, format!("{}\n", crate::FORMAT_VERSION))
}
