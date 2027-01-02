//! What the application does by itself after a change, done here after a change made by a program:
//! a ticked box completes its card, a completed card ticks its boxes, and a repeating card comes back.

use std::collections::{BTreeMap, BTreeSet};

use crate::policy::Scope;
use notecraft_core::{Block, DocId, Workspace, cards, kanban};

/// The cards of every board and whether each is completed.
fn done_cards(ws: &Workspace) -> BTreeMap<(String, String), bool> {
    let mut found = BTreeMap::new();
    for (db, d) in &ws.dbs {
        for rid in d.rows.keys() {
            if let Some((_, done)) = cards::state_of(ws, db, rid) {
                found.insert((db.clone(), rid.clone()), done);
            }
        }
    }
    found
}

pub(super) struct Before {
    boxes: BTreeMap<DocId, Vec<Block>>,
    done: BTreeMap<(String, String), bool>,
}

impl Before {
    pub(super) fn take(ws: &Workspace) -> Before {
        Before { boxes: cards::snapshot(ws), done: done_cards(ws) }
    }

    /// Nothing outside the scope of the server follows: a line written inside it must not reach a
    /// card it could not change directly.
    pub(super) fn follow(self, ws: &mut Workspace, scope: &Scope) -> notecraft_core::Result<()> {
        let reach = |ws: &Workspace, db: &str, rid: &str| {
            !scope.is_active() || scope.contains(ws, &DocId::Row(db.to_string(), rid.to_string()))
        };
        cards::push_all(ws, &self.boxes, &reach)?;
        let changed: BTreeMap<(String, String), bool> = done_cards(ws)
            .into_iter()
            .filter(|(card, done)| self.done.get(card).map_or(*done, |was| was != done))
            .filter(|((db, rid), _)| reach(ws, db, rid))
            .collect();
        if changed.is_empty() {
            return Ok(());
        }
        // repeating cards come back, and the board applies its rules
        let boards: BTreeSet<&String> = changed.keys().map(|(db, _)| db).collect();
        for db in boards {
            kanban::renew_where(ws, db, &|ws, rid| reach(ws, db, rid))?;
        }
        // the lines tied to those cards show it at once, without waiting for their page to be opened
        let tied: Vec<DocId> = cards::snapshot(ws)
            .into_iter()
            .filter(|(doc, blocks)| {
                !ws.is_locked(doc)
                    && (!scope.is_active() || scope.contains(ws, doc))
                    && blocks
                        .iter()
                        .filter_map(|b| cards::card_of(&b.text))
                        .any(|(db, rid)| changed.contains_key(&(db.to_string(), rid.to_string())))
            })
            .map(|(doc, _)| doc)
            .collect();
        for doc in tied {
            if cards::pull_checks(ws, &doc) {
                ws.touch(&doc);
                ws.save(&doc)?;
            }
        }
        Ok(())
    }
}
