//! Dependencies between the cards of a board: "depends on" is stored, "blocks" is deduced.

use super::*;

const NAMES: [&str; 2] = ["Dépend de", "Depends on"];

/// The relation of a database to itself that holds the dependencies.
pub(super) fn depends_prop<'a>(schema: &'a database::Schema, db: &str) -> Option<&'a Property> {
    schema.properties.iter().find(|p| {
        p.kind == PropKind::Relation
            && p.relation_db.as_deref().is_none_or(|t| t == db)
            && NAMES.contains(&p.name.as_str())
    })
}

/// The cards `rid` waits for, leaving out the ones in the trash.
pub(super) fn depends_on(ws: &Workspace, db: &str, rid: &str) -> Vec<String> {
    let d = &ws.dbs[db];
    let Some(p) = depends_prop(&d.schema, db) else { return Vec::new() };
    match d.rows.get(rid).map(|r| r.value(p)) {
        Some(PropValue::Multi(ids)) => {
            ids.into_iter().filter(|id| d.rows.get(id).is_some_and(|r| r.meta.trashed.is_none())).collect()
        }
        _ => Vec::new(),
    }
}

/// The cards that wait for `rid`.
pub(super) fn blocks_of(ws: &Workspace, db: &str, rid: &str) -> Vec<String> {
    // asked for every card on every frame: nothing to look through on a board without dependencies
    if depends_prop(&ws.dbs[db].schema, db).is_none() {
        return Vec::new();
    }
    let mut rows: Vec<String> = ws.dbs[db]
        .live_rows()
        .map(|r| r.meta.id.clone())
        .filter(|id| depends_on(ws, db, id).iter().any(|d| d == rid))
        .collect();
    rows.sort();
    rows
}

/// Whether `from` waits for `to`, directly or through other cards.
pub(super) fn waits_for(ws: &Workspace, db: &str, from: &str, to: &str) -> bool {
    let (mut seen, mut next) = (std::collections::HashSet::new(), vec![from.to_string()]);
    while let Some(id) = next.pop() {
        for dep in depends_on(ws, db, &id) {
            if dep == to {
                return true;
            }
            if seen.insert(dep.clone()) {
                next.push(dep);
            }
        }
    }
    false
}

/// Make `rid` depend on `other`, or stop depending on it. A loop of dependencies is refused.
pub(super) fn set_dependency(
    ws: &mut Workspace,
    db: &str,
    rid: &str,
    other: &str,
    on: bool,
    lang: Lang,
    actions: &mut Vec<DbAction>,
) {
    if on && (rid == other || waits_for(ws, db, other, rid)) {
        return;
    }
    if depends_prop(&ws.dbs[db].schema, db).is_none() {
        let name = if lang == Lang::Fr { NAMES[0] } else { NAMES[1] };
        match ws.add_property(db, name, PropKind::Relation) {
            Ok(pid) => {
                if let Some(p) = ws.dbs.get_mut(db).and_then(|d| d.schema.properties.iter_mut().find(|p| p.id == pid)) {
                    p.relation_db = Some(db.to_string());
                }
                save_schema(ws, db, actions);
            }
            Err(e) => {
                actions.push(DbAction::Error(e.to_string()));
                return;
            }
        }
    }
    let Some(p) = depends_prop(&ws.dbs[db].schema, db).cloned() else { return };
    let mut ids = depends_on(ws, db, rid);
    ids.retain(|id| id != other);
    if on {
        ids.push(other.to_string());
    }
    set_row_value(ws, db, rid, &p, PropValue::Multi(ids), actions);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dependencies_are_read_both_ways_and_never_loop() {
        let dir = tempfile::tempdir().unwrap();
        let mut ws = Workspace::open(dir.path().join("w")).unwrap();
        let db = ws.create_database(None, "T").unwrap();
        let [a, b, c] = ["a", "b", "c"].map(|t| ws.add_row(&db, None, t).unwrap());
        let mut actions = Vec::new();
        set_dependency(&mut ws, &db, &a, &b, true, Lang::Fr, &mut actions);
        set_dependency(&mut ws, &db, &b, &c, true, Lang::Fr, &mut actions);
        set_dependency(&mut ws, &db, &c, &a, true, Lang::Fr, &mut actions);
        assert!(depends_on(&ws, &db, &c).is_empty(), "c cannot wait for a, which waits for c");
        assert_eq!(blocks_of(&ws, &db, &b), vec![a.clone()]);
        assert!(waits_for(&ws, &db, &a, &c));
        set_dependency(&mut ws, &db, &a, &b, false, Lang::Fr, &mut actions);
        assert!(depends_on(&ws, &db, &a).is_empty());
        assert!(actions.is_empty());
    }
}
