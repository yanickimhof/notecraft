//! Tools on databases: views, templates, properties and rows.

use super::*;

pub(super) fn create_view(ws: &mut Workspace, args: &Value, _policy: &Policy, _scope: &Scope) -> R {
    let db = find_db(ws, need(args, "database")?)?;
    let kind_name = need(args, "kind")?;
    let kind: ViewKind = serde_json::from_value(json!(kind_name.to_lowercase()))
        .map_err(|_| ToolError::Failed(format!("unknown view kind {kind_name}")))?;
    let mut view = View::new(need(args, "name")?, kind);
    apply_view_spec(ws, &db, &mut view, args)?;
    apply_view_extras(ws, &db, &mut view, args)?;
    let id = view.id.clone();
    db_mut(ws, &db)?.schema.views.push(view);
    ws.save_schema(&db)?;
    Ok(format!("Added the view \"{}\" (id {id}).", need(args, "name")?))
}

pub(super) fn update_view(ws: &mut Workspace, args: &Value, _policy: &Policy, _scope: &Scope) -> R {
    let db = find_db(ws, need(args, "database")?)?;
    let at = find_view_index(ws, &db, need(args, "view")?)?;
    let mut view = ws.dbs[&db].schema.views[at].clone();
    if let Some(n) = str_arg(args, "name") {
        view.name = n.to_string();
    }
    if let Some(k) = str_arg(args, "kind") {
        view.kind = serde_json::from_value(json!(k.to_lowercase()))
            .map_err(|_| ToolError::Failed(format!("unknown view kind {k}")))?;
    }
    if args.get("filter").is_some() {
        view.filter.rules.clear();
    }
    let clear_group = matches!(args.get("group_by"), Some(Value::String(s)) if s.is_empty());
    if !clear_group {
        apply_view_spec(ws, &db, &mut view, args)?;
    } else {
        view.group_by = None;
    }
    apply_view_extras(ws, &db, &mut view, args)?;
    db_mut(ws, &db)?.schema.views[at] = view;
    ws.save_schema(&db)?;
    Ok("Updated the view.".into())
}

pub(super) fn delete_view(ws: &mut Workspace, args: &Value, _policy: &Policy, _scope: &Scope) -> R {
    let db = find_db(ws, need(args, "database")?)?;
    let at = find_view_index(ws, &db, need(args, "view")?)?;
    if ws.dbs[&db].schema.views.len() <= 1 {
        return fail("a database keeps at least one view");
    }
    let removed = db_mut(ws, &db)?.schema.views.remove(at);
    ws.save_schema(&db)?;
    Ok(format!("Deleted the view \"{}\".", removed.name))
}

pub(super) fn create_template(ws: &mut Workspace, args: &Value, _policy: &Policy, _scope: &Scope) -> R {
    let db = find_db(ws, need(args, "database")?)?;
    let tid = ws.add_template(&db, need(args, "name")?)?;
    if let Some(Value::Object(props)) = args.get("properties") {
        set_properties(ws, &db, &tid, props, true)?;
    }
    if let Some(md) = str_arg(args, "markdown") {
        row_mut(ws, &db, &tid, true)?.blocks = blocks::from_markdown(md);
    }
    ws.save_template(&db, &tid)?;
    Ok(format!("Added the template \"{}\" (id {tid}).", need(args, "name")?))
}

pub(super) fn delete_template(ws: &mut Workspace, args: &Value, _policy: &Policy, _scope: &Scope) -> R {
    let db = find_db(ws, need(args, "database")?)?;
    let key = need(args, "template")?;
    let tid = ws.dbs[&db]
        .templates
        .iter()
        .find(|(id, t)| id.as_str() == key || t.meta.title.eq_ignore_ascii_case(key))
        .map(|(id, _)| id.clone())
        .ok_or_else(|| ToolError::Failed(format!("template not found: {key}")))?;
    ws.delete_template(&db, &tid)?;
    Ok("Deleted the template.".into())
}

pub(super) fn list_databases(ws: &mut Workspace, _args: &Value, _policy: &Policy, scope: &Scope) -> R {
    let mut out = Vec::new();
    for id in ws.dbs.keys() {
        if ws.is_live(&DocId::Database(id.clone())) && scope.contains(ws, &DocId::Database(id.clone())) {
            let mut v = schema_json(ws, id);
            v["rows"] = json!(ws.dbs[id].live_rows().count());
            out.push(v);
        }
    }
    Ok(serde_json::to_string_pretty(&out).unwrap_or_default())
}

pub(super) fn get_database(ws: &mut Workspace, args: &Value, _policy: &Policy, _scope: &Scope) -> R {
    let db = find_db(ws, need(args, "database")?)?;
    let mut v = schema_json(ws, &db);
    let view = View::new("all", ViewKind::Table);
    let all = database::sorted_rows(&ws.dbs[&db], &view);
    let cap = limit(args, 200);
    v["total_rows"] = json!(all.len());
    v["truncated"] = json!(all.len() > cap);
    v["rows"] = json!(all.iter().take(cap).map(|r| row_json(ws, &db, r)).collect::<Vec<_>>());
    v["templates"] = json!(ws.dbs[&db]
        .templates
        .values()
        .map(|t| json!({"id": t.meta.id, "name": t.meta.title}))
        .collect::<Vec<_>>());
    Ok(serde_json::to_string_pretty(&v).unwrap_or_default())
}

pub(super) fn create_database(ws: &mut Workspace, args: &Value, _policy: &Policy, _scope: &Scope) -> R {
    let title = need(args, "title")?;
    let parent = match str_arg(args, "parent") {
        Some(p) => Some(find_page_id(ws, p)?),
        None => None,
    };
    let id = ws.create_database(parent.as_deref(), title)?;
    if let Some(kind) = str_arg(args, "view") {
        let k: ViewKind =
            serde_json::from_value(json!(kind)).map_err(|_| ToolError::Failed(format!("unknown view {kind}")))?;
        if let Some(v) = db_mut(ws, &id)?.schema.views.first_mut() {
            v.kind = k;
            v.name = kind[..1].to_uppercase() + &kind[1..];
        }
        ws.save_schema(&id)?;
    }
    if let Some(Value::Array(props)) = args.get("properties") {
        for p in props {
            let name = p
                .get("name")
                .and_then(Value::as_str)
                .ok_or_else(|| ToolError::Failed("each property needs a name".into()))?;
            let kind = parse_kind(p.get("type").and_then(Value::as_str).unwrap_or("text"))?;
            let pid = ws.add_property(&id, name, kind)?;
            add_options(ws, &id, &pid, p.get("options"))?;
        }
    }
    // Shown in the page it belongs to, not only as a sub-page.
    if let Some(pid) = &parent {
        let doc = DocId::Page(pid.clone());
        if ws.blocks(&doc).is_some() {
            let t = ws.dbs[&id].schema.title.clone();
            body_mut(ws, &doc)?.push(Block::new(BlockKind::Database, t));
            save_body(ws, &doc)?;
        }
    }
    Ok(format!("Created database \"{title}\" (id {id})."))
}

pub(super) fn add_property(ws: &mut Workspace, args: &Value, _policy: &Policy, _scope: &Scope) -> R {
    let db = find_db(ws, need(args, "database")?)?;
    let kind = parse_kind(need(args, "type")?)?;
    let pid = ws.add_property(&db, need(args, "name")?, kind)?;
    add_options(ws, &db, &pid, args.get("options"))?;
    if let Some(rel) = str_arg(args, "relation_database") {
        let target = find_db(ws, rel)?;
        if let Some(p) = db_mut(ws, &db)?.schema.properties.iter_mut().find(|p| p.id == pid) {
            p.relation_db = Some(target);
        }
        ws.save_schema(&db)?;
    }
    if let Some(f) = str_arg(args, "formula") {
        notecraft_core::formula::check(f).map_err(|e| ToolError::Failed(format!("formula: {e}")))?;
        if let Some(p) = db_mut(ws, &db)?.schema.properties.iter_mut().find(|p| p.id == pid) {
            p.formula = f.to_string();
        }
        ws.save_schema(&db)?;
    }
    if let Some(rel) = str_arg(args, "rollup_relation") {
        let rel = find_prop(ws, &db, rel)?;
        let other = rel.relation_db.clone().unwrap_or_else(|| db.clone());
        let target = match str_arg(args, "rollup_property") {
            Some(n) => find_prop(ws, &other, n)?.id,
            None => String::new(),
        };
        let func = str_arg(args, "rollup_function").unwrap_or("count");
        let func = notecraft_core::formula::RollupFunc::from_key(&func.to_lowercase())
            .ok_or_else(|| ToolError::Failed(format!("unknown rollup_function {func}")))?;
        if let Some(p) = db_mut(ws, &db)?.schema.properties.iter_mut().find(|p| p.id == pid) {
            p.rollup = Some(notecraft_core::formula::Rollup { relation: rel.id, target, func });
        }
        ws.save_schema(&db)?;
    }
    Ok(format!("Added property (id {pid})."))
}

pub(super) fn rename_property(ws: &mut Workspace, args: &Value, _policy: &Policy, _scope: &Scope) -> R {
    let db = find_db(ws, need(args, "database")?)?;
    let p = find_prop(ws, &db, need(args, "property")?)?;
    ws.rename_property(&db, &p.id, need(args, "new_name")?)?;
    Ok("Property renamed.".into())
}

pub(super) fn delete_property(ws: &mut Workspace, args: &Value, _policy: &Policy, _scope: &Scope) -> R {
    let db = find_db(ws, need(args, "database")?)?;
    let p = find_prop(ws, &db, need(args, "property")?)?;
    ws.delete_property(&db, &p.id)?;
    Ok(format!("Deleted property {}.", p.name))
}

pub(super) fn add_row(ws: &mut Workspace, args: &Value, _policy: &Policy, _scope: &Scope) -> R {
    let db = find_db(ws, need(args, "database")?)?;
    let title = need(args, "title")?;
    let card = card_args(args)?;
    let rid = ws.add_row(&db, None, title)?;
    finish_row(ws, &db, &rid, args, card)?;
    Ok(format!("Added row \"{title}\" (id {rid})."))
}

pub(super) fn add_row_from_template(ws: &mut Workspace, args: &Value, _policy: &Policy, _scope: &Scope) -> R {
    let db = find_db(ws, need(args, "database")?)?;
    let key = need(args, "template")?;
    let tpl = ws.dbs[&db]
        .templates
        .iter()
        .find(|(id, t)| id.as_str() == key || t.meta.title.eq_ignore_ascii_case(key))
        .map(|(id, _)| id.clone())
        .ok_or_else(|| ToolError::Failed(format!("template not found: {key}")))?;
    let title = need(args, "title")?;
    let card = card_args(args)?;
    let rid = ws.add_row(&db, Some(&tpl), title)?;
    row_mut(ws, &db, &rid, false)?.meta.title = title.to_string();
    finish_row(ws, &db, &rid, args, card)?;
    Ok(format!("Added row \"{title}\" from template (id {rid})."))
}

pub(super) fn update_row(ws: &mut Workspace, args: &Value, _policy: &Policy, _scope: &Scope) -> R {
    let db = find_db(ws, need(args, "database")?)?;
    let rid = find_row(ws, &db, need(args, "row")?)?;
    let card = card_args(args)?;
    ws.snapshot_docs(&[DocId::Row(db.clone(), rid.clone())], "update_row")?;
    let before = ws.dbs[&db].rows[&rid].clone();
    let changed = (|| -> Result<(), ToolError> {
        if let Some(Value::Object(props)) = args.get("properties") {
            set_properties(ws, &db, &rid, props, false)?;
        }
        if let Some(md) = str_arg(args, "markdown") {
            row_mut(ws, &db, &rid, false)?.blocks.extend(blocks::from_markdown(md));
        }
        apply_card_args(ws, &db, &rid, card)
    })();
    if let Err(e) = changed {
        *row_mut(ws, &db, &rid, false)? = before;
        return Err(e);
    }
    if let Some(t) = str_arg(args, "title") {
        row_mut(ws, &db, &rid, false)?.meta.title = t.to_string();
    }
    ws.touch(&DocId::Row(db.clone(), rid.clone()));
    ws.save_row(&db, &rid)?;
    Ok(format!("Updated row {rid}."))
}

pub(super) fn delete_row(ws: &mut Workspace, args: &Value, _policy: &Policy, _scope: &Scope) -> R {
    let db = find_db(ws, need(args, "database")?)?;
    let rid = find_row(ws, &db, need(args, "row")?)?;
    ws.trash_doc(&DocId::Row(db, rid.clone()))?;
    Ok(format!("Moved row {rid} to the trash."))
}

pub(super) fn query_rows(ws: &mut Workspace, args: &Value, _policy: &Policy, _scope: &Scope) -> R {
    let db = find_db(ws, need(args, "database")?)?;
    let schema = ws.dbs[&db].schema.clone();
    let mut view = match str_arg(args, "view") {
        Some(v) => schema
            .views
            .iter()
            .find(|x| x.name.eq_ignore_ascii_case(v) || x.id == v)
            .cloned()
            .ok_or_else(|| ToolError::Failed(format!("view not found: {v}")))?,
        None => View::new("query", ViewKind::Table),
    };
    if str_arg(args, "view").is_some() && view.kind == ViewKind::Board && args.get("group_by").is_none() {
        // a board view keeps its grouping
    } else if str_arg(args, "view").is_none() {
        view.group_by = None;
    }
    apply_view_spec(ws, &db, &mut view, args)?;
    let max = limit(args, 100);
    let d = &ws.dbs[&db];
    if view.group_by.is_some() {
        let groups = database::query(d, &view);
        let out: Vec<Value> = groups
            .iter()
            .filter(|g| !g.rows.is_empty())
            .map(|g| json!({"group": g.key, "rows": g.rows.iter().take(max).map(|r| row_json(ws, &db, r)).collect::<Vec<_>>()}))
            .collect();
        Ok(serde_json::to_string_pretty(&out).unwrap_or_default())
    } else {
        let rows: Vec<Value> = database::sorted_rows(d, &view).iter().take(max).map(|r| row_json(ws, &db, r)).collect();
        Ok(serde_json::to_string_pretty(&rows).unwrap_or_default())
    }
}

pub(super) fn list_templates(ws: &mut Workspace, args: &Value, _policy: &Policy, _scope: &Scope) -> R {
    let db = find_db(ws, need(args, "database")?)?;
    let d = &ws.dbs[&db];
    let out: Vec<Value> = d
        .templates
        .values()
        .map(|t| {
            let mut props = Map::new();
            for p in d.schema.properties.iter().filter(|p| p.kind != PropKind::Title) {
                let v = t.value(p);
                if !v.is_empty() {
                    props.insert(p.name.clone(), Value::String(if p.kind == PropKind::Text {
                        notecraft_core::inline::plain(&v.display())
                    } else {
                        v.display()
                    }));
                }
            }
            json!({"id": t.meta.id, "name": t.meta.title, "properties": props, "markdown": blocks::to_markdown(&t.blocks)})
        })
        .collect();
    Ok(serde_json::to_string_pretty(&out).unwrap_or_default())
}

pub(super) fn move_card(ws: &mut Workspace, args: &Value, _policy: &Policy, _scope: &Scope) -> R {
    let db = find_db(ws, need(args, "database")?)?;
    let rid = find_row(ws, &db, need(args, "row")?)?;
    let to = find_db(ws, need(args, "to_database")?)?;
    if to == db {
        return fail("the card is already on this board; change its status to move it between lists");
    }
    ws.ensure_unlocked(&DocId::Database(to.clone()))?;
    ensure_not_published(ws, &[DocId::Row(db.clone(), rid.clone())])?;
    ws.snapshot_docs(&[DocId::Row(db.clone(), rid.clone())], "move_card")?;
    let title = ws.dbs[&db].rows[&rid].meta.title.clone();
    let new = kanban::move_card(ws, &db, &rid, &to)?;
    let board = ws.dbs[&to].schema.title.clone();
    Ok(format!("Moved \"{title}\" to \"{board}\" (new id {new}). The original is in the trash."))
}

fn position(args: &Value) -> Option<usize> {
    args.get("position").and_then(Value::as_u64).map(|p| usize::try_from(p).unwrap_or(usize::MAX))
}

pub(super) fn add_list(ws: &mut Workspace, args: &Value, _policy: &Policy, _scope: &Scope) -> R {
    let db = find_db(ws, need(args, "database")?)?;
    let name = need(args, "name")?;
    let group = match str_arg(args, "group") {
        Some(g) => Some(
            serde_json::from_value::<StatusGroup>(json!(g))
                .map_err(|_| ToolError::Failed(format!("unknown group {g}; use to_do, in_progress or complete")))?,
        ),
        None => None,
    };
    kanban::add_list(ws, &db, name, position(args), group)?;
    Ok(format!("Added the list \"{name}\"."))
}

pub(super) fn rename_list(ws: &mut Workspace, args: &Value, _policy: &Policy, _scope: &Scope) -> R {
    let db = find_db(ws, need(args, "database")?)?;
    let new = need(args, "new_name")?;
    ws.snapshot_docs(&[DocId::Database(db.clone())], "rename_list")?;
    kanban::rename_list(ws, &db, need(args, "list")?, new)?;
    Ok(format!("Renamed the list to \"{new}\"."))
}

pub(super) fn move_list(ws: &mut Workspace, args: &Value, _policy: &Policy, _scope: &Scope) -> R {
    let db = find_db(ws, need(args, "database")?)?;
    let at = position(args).ok_or_else(|| ToolError::Failed("position must be a number, 0 = first".into()))?;
    kanban::move_list(ws, &db, need(args, "list")?, at)?;
    Ok("Moved the list.".into())
}

pub(super) fn delete_list(ws: &mut Workspace, args: &Value, _policy: &Policy, _scope: &Scope) -> R {
    let db = find_db(ws, need(args, "database")?)?;
    ws.snapshot_docs(&[DocId::Database(db.clone())], "delete_list")?;
    let n = kanban::delete_list(ws, &db, need(args, "list")?, str_arg(args, "move_to"))?;
    Ok(format!("Deleted the list; {n} card(s) moved."))
}
