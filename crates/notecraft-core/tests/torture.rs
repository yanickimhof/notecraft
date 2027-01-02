//! Long random sequences on a workspace: what is in memory must be what a restart reads back, and
//! two programs writing the same folder (the app and the MCP server, or two Macs through a synced
//! folder) must never lose a saved line.
#![allow(clippy::unwrap_used)]

use notecraft_core::blocks::{self, Block};
use notecraft_core::{DocId, Workspace};
use std::collections::BTreeMap;
use std::path::Path;

struct Rng(u64);
impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n.max(1) as u64) as usize
    }
}

fn title(r: &mut Rng) -> String {
    let odd = [
        "Plan",
        "été à Genève",
        "a/b\\c",
        "..",
        ".hidden",
        "CON",
        "x:y*z?",
        "  spaced  ",
        "[[link]]",
        "quote \"it\" 'now'",
        "key: value",
        "#tag",
        "---",
        "🎿 ski",
        "true",
        "null",
        "123",
        "trailing.",
        "A|B",
    ];
    match r.below(12) {
        0 => "é".repeat(300),
        1 => "🎿".repeat(200),
        2 => String::new(),
        _ => odd[r.below(odd.len())].to_string(),
    }
}

/// Title, parent, tags, in the trash, text.
type Kept = (String, Option<String>, Vec<String>, bool, String);

/// What must survive a restart, page by page.
fn state(w: &Workspace) -> BTreeMap<String, Kept> {
    w.pages
        .iter()
        .map(|(id, p)| {
            (
                id.clone(),
                (
                    p.meta.title.clone(),
                    p.meta.parent.clone(),
                    p.meta.tags.clone(),
                    p.meta.trashed.is_some(),
                    // a space at the end of a line is not kept by Markdown
                    blocks::to_markdown(&p.blocks).lines().map(str::trim_end).collect::<Vec<_>>().join("\n"),
                ),
            )
        })
        .collect()
}

#[test]
fn what_is_in_memory_is_what_a_restart_reads() {
    for seed in 1..=12u64 {
        let dir = tempfile::tempdir().unwrap();
        let (root, index) = (dir.path().join("notes"), dir.path().join("index/i.db"));
        let mut w = Workspace::open_at(&root, &index).unwrap();
        let mut r = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let mut trace: Vec<String> = Vec::new();
        for step in 0..250 {
            let ids: Vec<String> = {
                let mut v: Vec<String> =
                    w.pages.values().filter(|p| p.meta.trashed.is_none()).map(|p| p.meta.id.clone()).collect();
                v.sort();
                v
            };
            let pick = |r: &mut Rng| ids.get(r.below(ids.len())).cloned();
            let op = r.below(8);
            let done: Result<String, notecraft_core::Error> = match (op, pick(&mut r)) {
                (0, _) | (_, None) => {
                    let parent = if r.below(2) == 0 { pick(&mut r) } else { None };
                    let t = title(&mut r);
                    w.create_page(parent.as_deref(), &t).map(|id| format!("create {id} {t:?} in {parent:?}"))
                }
                (1, Some(id)) => {
                    let t = title(&mut r);
                    w.rename(&DocId::Page(id.clone()), &t).map(|()| format!("rename {id} {t:?}"))
                }
                (2, Some(id)) => {
                    let parent = if r.below(3) == 0 { None } else { pick(&mut r) };
                    w.move_to(&DocId::Page(id.clone()), parent.as_deref(), r.below(5))
                        .map(|()| format!("move {id} under {parent:?}"))
                }
                (3, Some(id)) => {
                    let text = format!("step {step} {}", title(&mut r).replace('\n', " "));
                    w.pages.get_mut(&id).unwrap().blocks.push(Block::paragraph(text));
                    w.save(&DocId::Page(id.clone())).map(|()| format!("write {id}"))
                }
                (4, Some(id)) => w.set_tags(&id, &[title(&mut r)]).map(|()| format!("tag {id}")),
                (5, Some(id)) => w.trash_doc(&DocId::Page(id.clone())).map(|()| format!("trash {id}")),
                (6, _) => match w.trash().first().map(|(d, _)| d.clone()) {
                    Some(d) => w.restore(&d).map(|()| format!("restore {}", d.id())),
                    None => Ok("nothing to restore".into()),
                },
                (_, Some(id)) => w.duplicate_page(&id).map(|n| format!("duplicate {id} as {n}")),
            };
            match done {
                Ok(what) => trace.push(what),
                // a refused move (into itself) is a normal answer; a disk error is not
                Err(notecraft_core::Error::Invalid(_)) => {}
                Err(e) => panic!("seed {seed} step {step} op {op}: {e}\n{}", trace.join("\n")),
            }
            if step % 25 == 24 {
                let live = state(&w);
                let again = Workspace::open_at(&root, dir.path().join("index/again.db")).unwrap();
                let read = state(&again);
                for (id, was) in &live {
                    assert_eq!(
                        read.get(id),
                        Some(was),
                        "seed {seed} step {step}: page {id} differs after a restart\n{}",
                        trace.join("\n")
                    );
                }
                assert_eq!(live.len(), read.len(), "seed {seed} step {step}: pages appeared");
                assert!(again.conflicts.is_empty(), "seed {seed} step {step}: conflicts after a restart");
            }
        }
    }
}

fn everything_on_disk(dir: &Path, out: &mut String) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            everything_on_disk(&p, out);
        } else if let Ok(t) = std::fs::read_to_string(&p) {
            out.push_str(&t);
            out.push('\n');
        }
    }
}

#[test]
fn two_writers_on_one_folder_never_lose_a_saved_line() {
    for seed in 1..=20u64 {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("notes");
        let mut a = Workspace::open_at(&root, dir.path().join("index/a.db")).unwrap();
        for k in 0..4 {
            a.create_page(None, &format!("Page {k}")).unwrap();
        }
        let db = a.create_database(None, "Tasks").unwrap();
        for k in 0..3 {
            a.add_row(&db, None, &format!("Row {k}")).unwrap();
        }
        let b = Workspace::open_at(&root, dir.path().join("index/b.db")).unwrap();
        let mut both = [a, b];
        let mut r = Rng(seed.wrapping_mul(0x2545_F491_4F6C_DD1D));
        let mut saved: Vec<(String, String)> = Vec::new();
        for step in 0..200 {
            let who = r.below(2);
            let w = &mut both[who];
            // half of the time the writer has not seen what the other one did
            if r.below(2) == 0 {
                w.sync_from_disk().unwrap();
            }
            let token = format!("TOKEN-{seed}-{step}-END");
            let mut pages: Vec<String> = w.pages.keys().cloned().collect();
            pages.sort();
            let mut rows: Vec<String> = w.dbs[&db].rows.keys().cloned().collect();
            rows.sort();
            let (doc, what) = match r.below(4) {
                0 => (DocId::Row(db.clone(), rows[r.below(rows.len())].clone()), "row body"),
                1 => {
                    let id = pages[r.below(pages.len())].clone();
                    let name = format!("Renamed {}", r.below(30));
                    let _ = w.rename(&DocId::Page(id), &name);
                    continue;
                }
                _ => (DocId::Page(pages[r.below(pages.len())].clone()), "page body"),
            };
            let Some(body) = w.blocks_mut(&doc) else { continue };
            body.push(Block::paragraph(token.clone()));
            w.touch(&doc);
            if w.save(&doc).is_ok() {
                saved.push((token, format!("writer {who}, {what} {}", doc.id())));
            }
        }
        let mut disk = String::new();
        everything_on_disk(&root, &mut disk);
        let lost: Vec<String> =
            saved.iter().filter(|(t, _)| !disk.contains(t)).map(|(t, how)| format!("{t} ({how})")).collect();
        assert!(lost.is_empty(), "seed {seed}: {} of {} saved lines lost: {lost:?}", lost.len(), saved.len());
    }
}

#[test]
fn very_long_titles_nested_deep_are_still_saved_and_read_back() {
    let dir = tempfile::tempdir().unwrap();
    let (root, index) = (dir.path().join("notes"), dir.path().join("index/i.db"));
    let mut w = Workspace::open_at(&root, &index).unwrap();
    let mut parent: Option<String> = None;
    for _ in 0..30 {
        parent = Some(w.create_page(parent.as_deref(), &"é".repeat(90)).unwrap());
    }
    // a deep branch taken under another deep page
    let top = w.create_page(None, &"🎿".repeat(60)).unwrap();
    let mut other = top.clone();
    for _ in 0..4 {
        other = w.create_page(Some(&other), &"ü".repeat(90)).unwrap();
    }
    w.move_to(&DocId::Page(top), parent.as_deref(), 0).unwrap();
    let again = Workspace::open_at(&root, dir.path().join("index/again.db")).unwrap();
    assert_eq!(state(&w), state(&again));
}
