//! Tools that read and edit a page block by block.

use super::*;

pub(super) fn append_blocks(ws: &mut Workspace, args: &Value, _policy: &Policy, _scope: &Scope) -> R {
    let doc = find_doc(ws, need(args, "page")?)?;
    let list = args
        .get("blocks")
        .and_then(Value::as_array)
        .ok_or_else(|| ToolError::Failed("blocks must be a list".into()))?;
    let new: Vec<Block> = list.iter().map(block_from_json).collect::<Result<_, _>>()?;
    let n = new.len();
    body_mut(ws, &doc)?.extend(new);
    save_body(ws, &doc)?;
    Ok(format!("Appended {n} block(s) to \"{}\".", ws.title(&doc)))
}

pub(super) fn get_blocks(ws: &mut Workspace, args: &Value, _policy: &Policy, _scope: &Scope) -> R {
    let doc = find_doc(ws, need(args, "page")?)?;
    let body = ws.blocks(&doc).ok_or_else(|| ToolError::Failed("no such page".into()))?;
    let list: Vec<Value> = body
        .iter()
        .enumerate()
        .map(|(i, b)| {
            let mut v = json!({"index": i, "type": block_kind_name(b), "text": b.text, "depth": b.depth});
            match &b.kind {
                BlockKind::Todo { checked } => v["checked"] = json!(checked),
                BlockKind::Code { lang } => v["language"] = json!(lang),
                BlockKind::Callout { icon } => v["icon"] = json!(icon),
                _ => {}
            }
            v
        })
        .collect();
    Ok(serde_json::to_string_pretty(&list).unwrap_or_default())
}

pub(super) fn insert_blocks(ws: &mut Workspace, args: &Value, _policy: &Policy, _scope: &Scope) -> R {
    let doc = find_doc(ws, need(args, "page")?)?;
    let list = args
        .get("blocks")
        .and_then(Value::as_array)
        .ok_or_else(|| ToolError::Failed("blocks must be a list".into()))?;
    let new: Vec<Block> = list.iter().map(block_from_json).collect::<Result<_, _>>()?;
    let n = new.len();
    let body = body_mut(ws, &doc)?;
    let at = block_index(args, "index", body.len(), true)?;
    body.splice(at..at, new);
    save_body(ws, &doc)?;
    Ok(format!("Inserted {n} block(s) at {at} in \"{}\".", ws.title(&doc)))
}

pub(super) fn update_block(ws: &mut Workspace, args: &Value, _policy: &Policy, _scope: &Scope) -> R {
    let doc = find_doc(ws, need(args, "page")?)?;
    ws.snapshot_docs(std::slice::from_ref(&doc), "update_block")?;
    let body = body_mut(ws, &doc)?;
    let i = block_index(args, "index", body.len(), false)?;
    check_expect(args, &body[i])?;
    let old = body[i].clone();
    if block_kind_name(&old) == "other" {
        return fail("this kind of block cannot be edited with this tool");
    }
    let mut new = if args.get("type").is_some() {
        let mut v = args.clone();
        if v.get("text").is_none() {
            v["text"] = json!(old.text);
        }
        if v.get("depth").is_none() {
            v["depth"] = json!(old.depth);
        }
        block_from_json(&v)?
    } else {
        let mut b = old.clone();
        if let Some(t) = str_arg(args, "text") {
            b.text = t.to_string();
        }
        if let Some(d) = args.get("depth").and_then(Value::as_u64) {
            b.depth = d.min(blocks::MAX_DEPTH as u64) as u8;
        }
        match &mut b.kind {
            BlockKind::Todo { checked } => {
                if let Some(c) = args.get("checked").and_then(Value::as_bool) {
                    *checked = c;
                }
            }
            BlockKind::Code { lang } => {
                if let Some(l) = str_arg(args, "language") {
                    *lang = l.to_string();
                }
            }
            BlockKind::Callout { icon } => {
                if let Some(c) = str_arg(args, "icon") {
                    *icon = c.to_string();
                }
            }
            _ => {}
        }
        b
    };
    new.id = old.id;
    new.color = old.color;
    body[i] = new;
    save_body(ws, &doc)?;
    Ok(format!("Updated block {i} of \"{}\".", ws.title(&doc)))
}

pub(super) fn move_block(ws: &mut Workspace, args: &Value, _policy: &Policy, _scope: &Scope) -> R {
    let doc = find_doc(ws, need(args, "page")?)?;
    ws.snapshot_docs(std::slice::from_ref(&doc), "move_block")?;
    let body = body_mut(ws, &doc)?;
    let from = block_index(args, "index", body.len(), false)?;
    let to = block_index(args, "to", body.len(), false)?;
    check_expect(args, &body[from])?;
    let b = body.remove(from);
    body.insert(to, b);
    save_body(ws, &doc)?;
    Ok(format!("Moved block {from} to {to}."))
}

pub(super) fn delete_block(ws: &mut Workspace, args: &Value, _policy: &Policy, _scope: &Scope) -> R {
    let doc = find_doc(ws, need(args, "page")?)?;
    ws.snapshot_docs(std::slice::from_ref(&doc), "delete_block")?;
    let body = body_mut(ws, &doc)?;
    let i = block_index(args, "index", body.len(), false)?;
    check_expect(args, &body[i])?;
    body.remove(i);
    save_body(ws, &doc)?;
    Ok(format!("Deleted block {i} of \"{}\".", ws.title(&doc)))
}
