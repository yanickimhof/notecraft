//! Lines of a text tied to the cards of a board: a box and its card are ticked together.

use std::collections::BTreeMap;

use crate::blocks::{Block, BlockKind};
use crate::database::{PropKind, PropValue, Property, StatusGroup};
use crate::workspace::{DocId, Workspace};

/// The start of the address a line keeps to the card it became.
pub const CARD_URL: &str = "notecraft://card/";

/// The database and the card a line is tied to.
pub fn card_of(text: &str) -> Option<(&str, &str)> {
    let rest = &text[text.find(CARD_URL)? + CARD_URL.len()..];
    rest[..rest.find(')')?].split_once('/')
}

/// The status of the database, and whether the card is completed.
pub fn state_of(ws: &Workspace, db: &str, rid: &str) -> Option<(Property, bool)> {
    let d = ws.dbs.get(db).filter(|d| d.schema.trashed.is_none() && !d.schema.locked)?;
    let row = d.rows.get(rid).filter(|r| r.meta.trashed.is_none())?;
    let status = d.schema.properties.iter().find(|p| p.kind == PropKind::Status)?;
    let group = status.option(&row.value(status).display()).and_then(|o| o.group);
    Some((status.clone(), group == Some(StatusGroup::Complete)))
}

/// Boxes ticked or unticked since `before` move their cards to the completed list, or back.
/// A box nobody touched never overrides what happened to its card elsewhere.
pub fn push_checks(ws: &mut Workspace, doc: &DocId, before: &[Block]) -> crate::Result<()> {
    // the same card may be tied to several lines: each is compared with its own former self
    let ticked = |blocks: &[Block], rid: &str, nth: usize| {
        blocks
            .iter()
            .filter_map(|b| match b.kind {
                BlockKind::Todo { checked } if card_of(&b.text).is_some_and(|c| c.1 == rid) => Some(checked),
                _ => None,
            })
            .nth(nth)
    };
    let Some(blocks) = ws.blocks_mut(doc) else { return Ok(()) };
    let lines: Vec<(String, String, bool)> = blocks
        .iter()
        .filter_map(|b| match b.kind {
            BlockKind::Todo { checked } => card_of(&b.text).map(|(db, rid)| (db.into(), rid.into(), checked)),
            _ => None,
        })
        .collect();
    for (at, (db, rid, checked)) in lines.iter().enumerate() {
        let (db, rid, checked) = (db.clone(), rid.clone(), *checked);
        let nth = lines[..at].iter().filter(|(_, r, _)| *r == rid).count();
        if ticked(before, &rid, nth).is_none_or(|was| was == checked) {
            continue;
        }
        let Some((status, done)) = state_of(ws, &db, &rid) else { continue };
        if done == checked {
            continue;
        }
        let group = if checked { StatusGroup::Complete } else { StatusGroup::ToDo };
        let Some(name) = status.options.iter().find(|o| o.group == Some(group)).map(|o| o.name.clone()) else {
            continue;
        };
        if let Some(row) = ws.dbs.get_mut(&db).and_then(|d| d.rows.get_mut(&rid)) {
            row.set_value(&status, PropValue::Select(name));
            row.touch();
        }
        ws.save_row(&db, &rid)?;
    }
    Ok(())
}

/// The text of every document holding tied lines, to be compared with itself after a change made
/// by a program other than the application (see [`push_all`]).
pub fn snapshot(ws: &Workspace) -> BTreeMap<DocId, Vec<Block>> {
    let tied = |blocks: &[Block]| blocks.iter().any(|b| b.text.contains(CARD_URL));
    let mut found = BTreeMap::new();
    for (id, p) in &ws.pages {
        if tied(&p.blocks) {
            found.insert(DocId::Page(id.clone()), p.blocks.clone());
        }
    }
    for (db, d) in &ws.dbs {
        for (id, r) in d.rows.iter().filter(|(_, r)| tied(&r.blocks)) {
            found.insert(DocId::Row(db.clone(), id.clone()), r.blocks.clone());
        }
    }
    found
}

/// Move the cards whose boxes were ticked or unticked since `before` was taken.
pub fn push_all(ws: &mut Workspace, before: &BTreeMap<DocId, Vec<Block>>) -> crate::Result<()> {
    for (doc, blocks) in before {
        push_checks(ws, doc, blocks)?;
    }
    Ok(())
}
