//! Tools that read or write files outside the workspace.

use super::*;

pub(super) fn add_attachment(ws: &mut Workspace, args: &Value, policy: &Policy, _scope: &Scope) -> R {
    let path = policy.check_local_path(&PathBuf::from(need(args, "path")?), &ws.root)?;
    if !path.is_file() {
        return fail(format!("no such file: {}", path.display()));
    }
    let rel = ws.add_asset(&path)?;
    if let Some(p) = str_arg(args, "page") {
        let doc = find_doc(ws, p)?;
        let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        let caption = str_arg(args, "caption").unwrap_or("").to_string();
        let block = if matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp") {
            Block::new(BlockKind::Image { path: rel.clone() }, caption)
        } else {
            let name = if caption.is_empty() {
                path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()
            } else {
                caption
            };
            Block::new(BlockKind::File { path: rel.clone() }, name)
        };
        body_mut(ws, &doc)?.push(block);
        save_body(ws, &doc)?;
    }
    Ok(format!("Copied to {rel}."))
}

pub(super) fn import_markdown(ws: &mut Workspace, args: &Value, policy: &Policy, _scope: &Scope) -> R {
    let path = policy.check_local_path(&PathBuf::from(need(args, "path")?), &ws.root)?;
    let parent = match str_arg(args, "parent") {
        Some(p) => Some(find_page_id(ws, p)?),
        None => None,
    };
    let (source, r) = notecraft_core::import_any::import_any(ws, &path, parent.as_deref())?;
    Ok(format!(
        "Imported {}{}.",
        notecraft_core::import_any::summary(source, &r),
        if r.skipped.is_empty() { String::new() } else { format!("; skipped: {}", r.skipped.join("; ")) }
    ))
}

pub(super) fn export_markdown(ws: &mut Workspace, args: &Value, policy: &Policy, _scope: &Scope) -> R {
    let dest = policy.check_local_path(&PathBuf::from(need(args, "destination")?), &ws.root)?;
    match str_arg(args, "page") {
        Some(p) => {
            let doc = find_any(ws, p)?;
            let main = import_export::export_doc(ws, &doc, &dest, true)?;
            Ok(format!("Exported to {}.", main.display()))
        }
        None => {
            let n = import_export::export_workspace(ws, &dest)?;
            Ok(format!("Exported {n} file(s) to {}.", dest.display()))
        }
    }
}
