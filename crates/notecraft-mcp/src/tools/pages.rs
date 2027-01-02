//! Tools on pages: reading, searching, writing, moving, reminders and the trash.

use super::*;

pub(super) fn list_pages(ws: &mut Workspace, args: &Value, _policy: &Policy, scope: &Scope) -> R {
    let mut out = String::new();
    if scope.is_active() {
        for root in scope.roots() {
            let icon = ws.icon(root);
            let icon = if icon.is_empty() { String::new() } else { format!("{icon} ") };
            let kind = if matches!(root, DocId::Database(_)) { " [database]" } else { "" };
            out.push_str(&format!("- {icon}{}{kind} (id {})\n", ws.title(root), root.id()));
            tree_text(ws, Some(root.id()), 1, &mut out);
        }
    } else {
        tree_text(ws, None, 0, &mut out);
    }
    if out.is_empty() {
        return Ok("The workspace is empty.".into());
    }
    // pages of 200 entries with a cursor
    let lines: Vec<&str> = out.lines().collect();
    let start = str_arg(args, "cursor").and_then(|c| c.parse::<usize>().ok()).unwrap_or(0).min(lines.len());
    let end = (start + PAGE_SIZE).min(lines.len());
    let mut page = lines[start..end].join("\n");
    if end < lines.len() {
        page.push_str(&format!("\nnext_cursor: {end}"));
    }
    Ok(page)
}

pub(super) fn get_page(ws: &mut Workspace, args: &Value, _policy: &Policy, scope: &Scope) -> R {
    let doc = find_doc(ws, need(args, "page")?)?;
    let mut out = format!("# {} {}\n\n", ws.icon(&doc), ws.title(&doc));
    let (created, updated, fav, parent) = match &doc {
        DocId::Page(id) => {
            let p = &ws.pages[id];
            (p.meta.created.clone(), p.meta.updated.clone(), p.meta.favorite, p.meta.parent.clone())
        }
        DocId::Row(db, r) => {
            let row = &ws.dbs[db].rows[r];
            (row.meta.created.clone(), row.meta.updated.clone(), false, Some(db.clone()))
        }
        DocId::Database(_) => unreachable!(),
    };
    out.push_str(&format!("id: {}\ncreated: {created}\nupdated: {updated}\n", doc.id()));
    if ws.is_locked(&doc) {
        out.push_str("locked: yes (read-only; only a person can unlock it in the app)\n");
    }
    if let Some(p) = parent {
        out.push_str(&format!("parent: {p} ({})\n", ws.path_label(&doc)));
    }
    if let DocId::Row(db, r) = &doc {
        let mut extra = json!({});
        card_fields(ws, db, &ws.dbs[db].rows[r], &mut extra);
        for (key, v) in extra.as_object().into_iter().flatten() {
            out.push_str(&format!("{key}: {}\n", v.as_str().map_or_else(|| v.to_string(), str::to_string)));
        }
    }
    if fav {
        out.push_str("favorite: true\n");
    }
    if ws.is_trashed(&doc) {
        out.push_str("in trash: true\n");
    }
    if let DocId::Page(id) = &doc {
        let tags = &ws.pages[id].meta.tags;
        if !tags.is_empty() {
            out.push_str(&format!("tags: {}\n", tags.join(", ")));
        }
    }
    if let DocId::Row(db, rid) = &doc {
        let d = &ws.dbs[db];
        let r = &d.rows[rid];
        for p in d.schema.properties.iter().filter(|p| p.kind != PropKind::Title) {
            out.push_str(&format!("{}: {}\n", p.name, ws.plain_value(db, r, p)));
        }
    }
    let links: Vec<String> = ws.backlinks(&doc).iter().filter(|d| scope.contains(ws, d)).map(|d| ws.title(d)).collect();
    if !links.is_empty() {
        out.push_str(&format!("Backlinks: {}\n", links.join(", ")));
    }
    let kids: Vec<String> = ws.children(Some(doc.id())).iter().map(|t| t.title.clone()).collect();
    if !kids.is_empty() {
        out.push_str(&format!("Sub-pages: {}\n", kids.join(", ")));
    }
    let md = blocks::to_markdown(ws.blocks(&doc).map(|b| b.as_slice()).unwrap_or(&[]));
    // very long pages can be read in slices: offset and max_chars count characters of the body
    let total = md.chars().count();
    let offset = args.get("offset").and_then(Value::as_u64).unwrap_or(0) as usize;
    let max = args.get("max_chars").and_then(Value::as_u64).map(|m| (m as usize).max(1));
    let (slice, more) = match max {
        Some(m) if offset > 0 || total > m => {
            let part: String = md.chars().skip(offset).take(m).collect();
            let left = total.saturating_sub(offset + part.chars().count());
            (part, left)
        }
        _ => (md, 0),
    };
    if offset > 0 || more > 0 {
        out.push_str(&format!("body: characters {offset}..{} of {total}\n", offset + slice.chars().count()));
    }
    out.push_str("\n<content>\n");
    out.push_str(&slice);
    out.push_str("\n</content>");
    if more > 0 {
        out.push_str(&format!(
            "\n[{more} more characters: call get_page again with offset={}. Never pass a partial body to update_page with mode replace.]",
            offset + slice.chars().count()
        ));
    }
    Ok(out)
}

pub(super) fn search(ws: &mut Workspace, args: &Value, _policy: &Policy, scope: &Scope) -> R {
    let q = need(args, "query")?;
    let want = limit(args, 20);
    let mut hits = ws.search(q, if scope.is_active() { 1000 } else { want });
    hits.retain(|h| scope.contains(ws, &h.doc));
    hits.truncate(want);
    if hits.is_empty() {
        return Ok("No results.".into());
    }
    Ok(hits
        .iter()
        .map(|h| {
            let snippet = h.snippet.replace(['\u{1}', '\u{2}'], "**").replace('\n', " ");
            format!(
                "{}{}",
                doc_line(ws, &h.doc),
                if snippet.is_empty() { String::new() } else { format!(": {snippet}") }
            )
        })
        .collect::<Vec<_>>()
        .join("\n"))
}

pub(super) fn backlinks(ws: &mut Workspace, args: &Value, _policy: &Policy, scope: &Scope) -> R {
    let doc = find_any(ws, need(args, "page")?)?;
    let mut links = ws.backlinks(&doc);
    links.retain(|d| scope.contains(ws, d));
    Ok(if links.is_empty() {
        "No backlinks.".into()
    } else {
        links.iter().map(|d| doc_line(ws, d)).collect::<Vec<_>>().join("\n")
    })
}

pub(super) fn recent_pages(ws: &mut Workspace, args: &Value, _policy: &Policy, scope: &Scope) -> R {
    let want = limit(args, 20);
    let mut r = ws.search("", if scope.is_active() { 1000 } else { want });
    r.retain(|h| scope.contains(ws, &h.doc));
    r.truncate(want);
    Ok(r.iter().map(|h| doc_line(ws, &h.doc)).collect::<Vec<_>>().join("\n"))
}

pub(super) fn favorites(ws: &mut Workspace, _args: &Value, _policy: &Policy, scope: &Scope) -> R {
    let mut f = ws.favorites();
    f.retain(|t| scope.contains(ws, &t.doc));
    Ok(if f.is_empty() {
        "No favourites.".into()
    } else {
        f.iter().map(|t| doc_line(ws, &t.doc)).collect::<Vec<_>>().join("\n")
    })
}

pub(super) fn create_page(ws: &mut Workspace, args: &Value, _policy: &Policy, _scope: &Scope) -> R {
    let title = need(args, "title")?;
    let parent = match str_arg(args, "parent") {
        Some(p) => Some(find_page_id(ws, p)?),
        None => None,
    };
    let id = ws.create_page(parent.as_deref(), title)?;
    let page = ws.pages.get_mut(&id).ok_or_else(|| ToolError::Failed(format!("page not found: {id}")))?;
    let mut notes = Vec::new();
    if let Some(md) = str_arg(args, "markdown") {
        let (b, n) = notecraft_core::import_rich_md::blocks_from_markdown(md);
        page.blocks = b;
        notes = n;
    }
    if let Some(icon) = str_arg(args, "icon") {
        page.meta.icon = icon.to_string();
    }
    ws.save_page(&id)?;
    Ok(format!("Created page \"{title}\" (id {id}).{}", notes_suffix(&notes)))
}

pub(super) fn replace_text(ws: &mut Workspace, args: &Value, _policy: &Policy, _scope: &Scope) -> R {
    let doc = find_doc(ws, need(args, "page")?)?;
    let old = need(args, "old")?;
    let new = args
        .get("new")
        .and_then(Value::as_str)
        .ok_or_else(|| ToolError::Failed("new is required (use an empty string to delete the passage)".into()))?;
    let all = args.get("all").and_then(Value::as_bool).unwrap_or(false);
    let md = blocks::to_markdown(ws.blocks(&doc).map(|b| b.as_slice()).unwrap_or(&[]));
    let count = md.matches(old).count();
    if count == 0 {
        return fail("old was not found in the page; copy it exactly from get_page (inside <content>)");
    }
    if count > 1 && !all {
        return fail(format!("old occurs {count} times; make it longer so it is unique, or pass all=true"));
    }
    let changed = if all { md.replace(old, new) } else { md.replacen(old, new, 1) };
    ws.snapshot_docs(std::slice::from_ref(&doc), "replace_text")?;
    *body_mut(ws, &doc)? = blocks::from_markdown(&changed);
    save_body(ws, &doc)?;
    Ok(format!("Replaced {} occurrence(s) in \"{}\".", if all { count } else { 1 }, ws.title(&doc)))
}

pub(super) fn update_page(ws: &mut Workspace, args: &Value, _policy: &Policy, _scope: &Scope) -> R {
    let doc = find_doc(ws, need(args, "page")?)?;
    let (new, notes) = notecraft_core::import_rich_md::blocks_from_markdown(need(args, "markdown")?);
    let replace = str_arg(args, "mode") == Some("replace");
    if replace {
        ws.snapshot_docs(std::slice::from_ref(&doc), "update_page (replace)")?;
    }
    let b = body_mut(ws, &doc)?;
    if replace {
        *b = new;
    } else {
        b.extend(new);
    }
    save_body(ws, &doc)?;
    Ok(format!("Updated \"{}\".{}", ws.title(&doc), notes_suffix(&notes)))
}

pub(super) fn lock_page(ws: &mut Workspace, args: &Value, _policy: &Policy, _scope: &Scope) -> R {
    if args.get("locked").and_then(Value::as_bool) == Some(false) {
        return fail("only a person can unlock, in the application");
    }
    let doc = find_any(ws, need(args, "page")?)?;
    ws.set_locked(&doc, true)?;
    Ok(format!("Locked \"{}\". It can only be unlocked from the app.", ws.title(&doc)))
}

pub(super) fn rename_page(ws: &mut Workspace, args: &Value, _policy: &Policy, _scope: &Scope) -> R {
    let doc = find_any(ws, need(args, "page")?)?;
    let title = need(args, "title")?;
    ws.rename(&doc, title)?;
    Ok(format!("Renamed to \"{title}\"."))
}

pub(super) fn move_page(ws: &mut Workspace, args: &Value, _policy: &Policy, _scope: &Scope) -> R {
    let doc = find_any(ws, need(args, "page")?)?;
    if matches!(doc, DocId::Row(..)) {
        return fail("rows stay in their database; use move_card to take a card to another board");
    }
    let parent = match str_arg(args, "parent") {
        Some(p) if !p.is_empty() => Some(find_page_id(ws, p)?),
        _ => None,
    };
    let count = ws.children(parent.as_deref()).len();
    let pos = args.get("position").and_then(Value::as_u64).map(|p| p as usize).unwrap_or(count);
    ws.move_to(&doc, parent.as_deref(), pos)?;
    Ok(format!(
        "Moved \"{}\" to {}.",
        ws.title(&doc),
        parent.map(|p| ws.title(&DocId::Page(p))).unwrap_or_else(|| "the top level".into())
    ))
}

pub(super) fn duplicate_page(ws: &mut Workspace, args: &Value, _policy: &Policy, _scope: &Scope) -> R {
    let n = match find_doc(ws, need(args, "page")?)? {
        DocId::Row(db, rid) => ws.duplicate_row(&db, &rid)?,
        doc => {
            let id = find_page_id(ws, doc.id())?;
            ws.duplicate_page(&id)?
        }
    };
    Ok(format!("Duplicated as id {n}."))
}

pub(super) fn set_icon(ws: &mut Workspace, args: &Value, _policy: &Policy, _scope: &Scope) -> R {
    let doc = find_any(ws, need(args, "page")?)?;
    ws.set_icon(&doc, need(args, "icon")?)?;
    Ok("Icon set.".into())
}

pub(super) fn set_cover(ws: &mut Workspace, args: &Value, _policy: &Policy, _scope: &Scope) -> R {
    let doc = find_any(ws, need(args, "page")?)?;
    let cover = need(args, "cover")?.trim();
    // a cover is a gradient or an image already inside the workspace's assets folder
    if !cover.is_empty() && !cover.starts_with("gradient:") {
        let ok = cover.starts_with("assets/")
            && !cover.split('/').any(|p| p == ".." || p.is_empty())
            && ws.root.join(cover).is_file();
        if !ok {
            return fail(format!(
                "cover must be gradient:0..7 or the path of an existing image under assets/ (got \"{cover}\"); add the file with add_attachment first"
            ));
        }
    }
    ws.set_cover(&doc, cover)?;
    Ok("Cover set.".into())
}

pub(super) fn set_favorite(ws: &mut Workspace, args: &Value, _policy: &Policy, _scope: &Scope) -> R {
    let doc = find_any(ws, need(args, "page")?)?;
    let fav = args.get("favorite").and_then(Value::as_bool).unwrap_or(true);
    ws.set_favorite(&doc, fav)?;
    Ok(if fav { "Added to favourites.".into() } else { "Removed from favourites.".into() })
}

pub(super) fn list_reminders(ws: &mut Workspace, _args: &Value, _policy: &Policy, scope: &Scope) -> R {
    let seen = |doc: &DocId| !scope.is_active() || scope.contains(ws, doc);
    let mut list: Vec<Value> = ws
        .reminders()
        .into_iter()
        .filter(|(id, _, _)| seen(&DocId::Page(id.clone())))
        .map(|(id, title, when)| json!({"page": title, "id": id, "when": when}))
        .collect();
    list.extend(ws.row_reminders().into_iter().filter(|(db, id, _, _)| seen(&DocId::Row(db.clone(), id.clone()))).map(
        |(db, id, title, when)| json!({"page": title, "id": id, "when": when, "database": ws.dbs[&db].schema.title}),
    ));
    list.sort_by(|a, b| a["when"].as_str().cmp(&b["when"].as_str()));
    Ok(serde_json::to_string_pretty(&list).unwrap_or_default())
}

pub(super) fn set_reminder(ws: &mut Workspace, args: &Value, _policy: &Policy, _scope: &Scope) -> R {
    let doc = find_doc(ws, need(args, "page")?)?;
    let when = args.get("when").and_then(Value::as_str).unwrap_or("").trim().to_string();
    let title = ws.title(&doc);
    let failed = |e: notecraft_core::Error| ToolError::Failed(e.to_string());
    let at = match &doc {
        DocId::Row(db, rid) => {
            ws.set_row_reminder(db, rid, &when).map_err(failed)?;
            ws.dbs[db].rows[rid].meta.reminder.clone()
        }
        _ => {
            let id = find_page_id(ws, doc.id())?;
            ws.set_reminder(&id, &when).map_err(failed)?;
            ws.pages.get(&id).map(|p| p.meta.reminder.clone()).unwrap_or_default()
        }
    };
    Ok(if when.is_empty() {
        format!("Cleared the reminder of \"{title}\".")
    } else {
        format!("Reminder for \"{title}\" set to {at}.")
    })
}

pub(super) fn trash_page(ws: &mut Workspace, args: &Value, _policy: &Policy, _scope: &Scope) -> R {
    let doc = find_any(ws, need(args, "page")?)?;
    let title = ws.title(&doc);
    ensure_not_published(ws, std::slice::from_ref(&doc))?;
    ws.trash_doc(&doc)?;
    Ok(format!("Moved \"{title}\" to the trash."))
}

pub(super) fn restore_page(ws: &mut Workspace, args: &Value, _policy: &Policy, scope: &Scope) -> R {
    let key = need(args, "page")?;
    let doc = ws
        .trash()
        .into_iter()
        .map(|(d, _)| d)
        // a title is shared by chance: only what this server may see answers to it
        .filter(|d| scope.contains(ws, d))
        .find(|d| d.id() == key || ws.title(d).eq_ignore_ascii_case(key))
        .ok_or_else(|| ToolError::Failed(format!("not in the trash: {key}")))?;
    ws.restore(&doc)?;
    Ok(format!("Restored \"{}\".", ws.title(&doc)))
}

pub(super) fn empty_trash(ws: &mut Workspace, args: &Value, _policy: &Policy, _scope: &Scope) -> R {
    if args.get("confirm").and_then(Value::as_bool) != Some(true) {
        return fail("set confirm: true to delete the trash for good");
    }
    let n = ws.trash().len();
    let trashed: Vec<DocId> = ws.trash().into_iter().map(|(d, _)| d).collect();
    ensure_not_published(ws, &trashed)?;
    ws.empty_trash()?;
    Ok(format!("Deleted {n} item(s) for good."))
}
