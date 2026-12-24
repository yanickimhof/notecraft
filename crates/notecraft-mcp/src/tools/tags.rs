//! Tools on page tags: listing them, finding pages by them and changing them.

use super::*;
use notecraft_core::tags;

/// A list of tags given by the client, normalised. `None` when the argument is absent;
/// anything that is not a list of usable words is refused rather than silently dropped,
/// so that a mistake never clears the tags of a page.
fn tag_list(args: &Value, key: &str) -> Result<Option<Vec<String>>, ToolError> {
    let Some(value) = args.get(key).filter(|v| !v.is_null()) else { return Ok(None) };
    let bad = || ToolError::Failed(format!("{key} must be a list of tags, such as [\"travel\", \"family\"]"));
    let mut out = Vec::new();
    for v in value.as_array().ok_or_else(bad)? {
        out.push(v.as_str().and_then(tags::normalize).ok_or_else(bad)?);
    }
    Ok(Some(tags::clean(&out)))
}

pub(super) fn list_tags(ws: &mut Workspace, _args: &Value, _policy: &Policy, scope: &Scope) -> R {
    let mut all = ws.all_tags();
    if scope.is_active() {
        // count only the pages the client may see: a tag used elsewhere does not exist for it
        for (tag, count) in &mut all {
            let pages = ws.pages_tagged(std::slice::from_ref(tag));
            *count = pages.iter().filter(|p| scope.contains(ws, &DocId::Page(p.id.clone()))).count();
        }
        all.retain(|(_, count)| *count > 0);
        all.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    }
    Ok(if all.is_empty() {
        "No tags.".into()
    } else {
        all.iter().map(|(tag, count)| format!("- {tag} ({count})")).collect::<Vec<_>>().join("\n")
    })
}

pub(super) fn find_by_tags(ws: &mut Workspace, args: &Value, _policy: &Policy, scope: &Scope) -> R {
    let wanted = tag_list(args, "tags")?.unwrap_or_default();
    if wanted.is_empty() {
        return fail("give at least one tag");
    }
    let mut found = ws.pages_tagged(&wanted);
    found.retain(|p| scope.contains(ws, &DocId::Page(p.id.clone())));
    if found.is_empty() {
        return Ok("No results.".into());
    }
    let want = limit(args, 100);
    let mut lines: Vec<String> = found
        .iter()
        .take(want)
        .map(|p| format!("{} [{}]", doc_line(ws, &DocId::Page(p.id.clone())), p.tags.join(", ")))
        .collect();
    if found.len() > want {
        lines.push(format!("{} more: raise limit.", found.len() - want));
    }
    Ok(lines.join("\n"))
}

pub(super) fn set_tags(ws: &mut Workspace, args: &Value, _policy: &Policy, _scope: &Scope) -> R {
    let id = find_page_id(ws, need(args, "page")?)?;
    let (all, add, remove) = (tag_list(args, "tags")?, tag_list(args, "add")?, tag_list(args, "remove")?);
    if all.is_none() && add.is_none() && remove.is_none() {
        return fail("give tags (replace them all), add or remove");
    }
    if all.is_some() && (add.is_some() || remove.is_some()) {
        return fail("give either tags or add/remove, not both");
    }
    let page = ws.pages.get(&id).ok_or_else(|| ToolError::Failed(format!("page not found: {id}")))?;
    let before = page.meta.tags.clone();
    let after = match all {
        Some(t) => t,
        None => {
            let gone = remove.unwrap_or_default();
            let mut t = before.clone();
            t.extend(add.unwrap_or_default());
            let mut t = tags::clean(&t);
            t.retain(|x| !gone.contains(x));
            t
        }
    };
    let doc = DocId::Page(id.clone());
    if after == before {
        return Ok(format!("Tags of \"{}\" unchanged.", ws.title(&doc)));
    }
    ws.snapshot_docs(std::slice::from_ref(&doc), "set_tags")?;
    ws.set_tags(&id, &after)?;
    Ok(format!(
        "Tags of \"{}\": {}.",
        ws.title(&doc),
        if after.is_empty() { "none".to_string() } else { after.join(", ") }
    ))
}
