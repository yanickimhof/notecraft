//! Files that were cut short, garbled or copied by hand: opening them must not panic, must not
//! destroy them, and must not cost the other pages anything. Cells take any text a hand may type,
//! and nothing written into an encrypted page reaches the disk in clear.
#![allow(clippy::unwrap_used)]

use notecraft_core::blocks::{self, Block};
use notecraft_core::database::{PropKind, PropValue};
use notecraft_core::{DocId, Workspace};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

struct Rng(u64);
impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n.max(1) as u64) as usize
    }
}

fn rng(seed: u64) -> Rng {
    Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
}

fn files(dir: &Path, out: &mut BTreeMap<PathBuf, Vec<u8>>) {
    for e in fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() {
            files(&p, out);
        } else {
            out.insert(p.clone(), fs::read(&p).unwrap_or_default());
        }
    }
}

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for e in fs::read_dir(from).unwrap().flatten() {
        let (p, t) = (e.path(), to.join(e.file_name()));
        if p.is_dir() {
            copy_dir(&p, &t);
        } else {
            fs::copy(&p, &t).unwrap();
        }
    }
}

fn open(dir: &Path) -> Workspace {
    Workspace::open_at(dir.join("notes"), dir.join("index/i.db")).unwrap()
}

fn garble(r: &mut Rng, bytes: &[u8]) -> Vec<u8> {
    let mut b = bytes.to_vec();
    let cut = r.below(b.len() + 1);
    let junk: [&[u8]; 8] =
        [b"\xff\xfe\x00", b"---\n", b"<<<<<<< HEAD\n", b": : :\n", b"\"", b"[[[[", b"\x00\x00\x00\x00", b"id: \n"];
    match r.below(7) {
        0 => b.truncate(cut),
        1 => b.clear(),
        2 => {
            b.splice(cut..cut, junk[r.below(junk.len())].iter().copied());
        }
        3 => {
            for _ in 0..1 + r.below(8) {
                if !b.is_empty() {
                    let i = r.below(b.len());
                    b[i] = r.below(256) as u8;
                }
            }
        }
        4 => {
            b.drain(..cut);
        }
        5 => b = junk[r.below(junk.len())].repeat(1 + r.below(2000)),
        _ => b = format!("---\nid: {}\ntitle: [a, b]\ntags: {{x: 1}}\n---\nbody", "../../etc").into_bytes(),
    }
    b
}

#[test]
fn damaged_files_are_kept_and_cost_the_other_pages_nothing() {
    let base = tempfile::tempdir().unwrap();
    let mut w = open(base.path());
    let mut pages = Vec::new();
    for i in 0..10 {
        let id = w.create_page(None, &format!("Page {i}")).unwrap();
        w.pages.get_mut(&id).unwrap().blocks = vec![Block::paragraph(format!("text of page {i}"))];
        w.save_page(&id).unwrap();
        pages.push(id);
    }
    let db = w.create_database(None, "Base").unwrap();
    w.add_property(&db, "Amount", PropKind::Number).unwrap();
    for i in 0..6 {
        w.add_row(&db, None, &format!("row {i}")).unwrap();
    }
    let sealed = w.create_page(None, "Sealed").unwrap();
    w.encrypt_page(&sealed, "a long passphrase 1").unwrap();
    drop(w);

    for seed in 1..=300u64 {
        let mut r = rng(seed);
        let dir = tempfile::tempdir().unwrap();
        copy_dir(&base.path().join("notes"), &dir.path().join("notes"));
        let mut all = BTreeMap::new();
        files(&dir.path().join("notes"), &mut all);
        let targets: Vec<PathBuf> = all
            .keys()
            .filter(|p| {
                let s = p.to_string_lossy();
                s.ends_with(".md") || s.ends_with(".json") || s.ends_with(".yaml") || s.ends_with(".yml")
            })
            .cloned()
            .collect();
        let mut damaged = BTreeMap::new();
        for _ in 0..1 + r.below(3) {
            let p = targets[r.below(targets.len())].clone();
            let new = garble(&mut r, &all[&p]);
            fs::write(&p, &new).unwrap();
            damaged.insert(p, new);
        }
        // a copy made by hand, with the same id inside
        if r.below(3) == 0 {
            let p = targets[r.below(targets.len())].clone();
            if !damaged.contains_key(&p) {
                let copy = p.with_file_name(format!("copy of {}", p.file_name().unwrap().to_string_lossy()));
                let text = fs::read(&p).unwrap();
                fs::write(&copy, &text).unwrap();
                damaged.insert(copy, text);
            }
        }

        let mut w = open(dir.path());
        // files are named after titles: find each page's own file by the id it holds
        let intact: Vec<&String> = pages
            .iter()
            .filter(|id| {
                let line = format!("id: {id}");
                let own = all.iter().find(|(_, b)| String::from_utf8_lossy(b).lines().any(|l| l == line));
                !damaged.contains_key(own.expect("every page has its file").0)
            })
            .collect();
        for id in &intact {
            let p = w.pages.get(*id).unwrap_or_else(|| panic!("seed {seed}: intact page {id} is missing"));
            assert!(blocks::to_markdown(&p.blocks).contains("text of page"), "seed {seed}: {id} lost its text");
        }
        // ordinary work goes on
        if let Some(id) = intact.first() {
            let id = (*id).clone();
            w.rename(&DocId::Page(id.clone()), "Renamed").unwrap_or_else(|e| panic!("seed {seed}: rename: {e}"));
            w.save_page(&id).unwrap();
        }
        w.create_page(None, "New one").unwrap();
        drop(w);
        let w = open(dir.path());
        drop(w);

        let mut after = BTreeMap::new();
        files(dir.path(), &mut after);
        for (p, bytes) in &damaged {
            assert!(
                after.values().any(|b| b == bytes),
                "seed {seed}: the content of {} ({} bytes) is gone",
                p.display(),
                bytes.len()
            );
        }
    }
}

const CELLS: [&str; 26] = [
    "",
    " ",
    "0",
    "-12.5",
    "1e309",
    "inf",
    "NaN",
    "true",
    "false",
    "null",
    "~",
    "2026-12-24",
    "31.02.2026",
    "a, b, c",
    ",,,",
    "- item",
    "key: value",
    "[1, 2]",
    "{a: 1}",
    "\"quoted\"",
    "line\nbreak",
    "---",
    "été 🎿",
    "|pipe|",
    "#hash",
    "  padded  ",
];

#[test]
fn any_text_typed_in_any_cell_is_read_back_as_it_was() {
    let kinds = [
        PropKind::Text,
        PropKind::Number,
        PropKind::Select,
        PropKind::MultiSelect,
        PropKind::Status,
        PropKind::Date,
        PropKind::Checkbox,
        PropKind::Url,
        PropKind::Email,
        PropKind::Phone,
        PropKind::Person,
    ];
    let dir = tempfile::tempdir().unwrap();
    let mut w = open(dir.path());
    let db = w.create_database(None, "Base").unwrap();
    for (i, k) in kinds.iter().enumerate() {
        w.add_property(&db, &format!("p{i}: odd, \"name\" #{i}"), *k).unwrap();
    }
    let props = w.dbs[&db].schema.properties.clone();
    let mut expected = BTreeMap::new();
    for (n, text) in CELLS.iter().enumerate() {
        let row = w.add_row(&db, None, text).unwrap();
        let mut values = Vec::new();
        for p in props.iter().filter(|p| p.name.starts_with('p')) {
            let v = PropValue::from_json(p.kind, Some(&serde_json::Value::String((*text).to_string())));
            w.dbs.get_mut(&db).unwrap().rows.get_mut(&row).unwrap().set_value(p, v);
        }
        w.save_row(&db, &row).unwrap_or_else(|e| panic!("cell {n} {text:?}: {e}"));
        for p in &props {
            values.push((p.name.clone(), w.dbs[&db].rows[&row].value(p)));
        }
        expected.insert(row, (*text, values));
    }
    drop(w);
    let w = open(dir.path());
    let mut wrong = Vec::new();
    for (row, (text, values)) in &expected {
        let r = w.dbs[&db].rows.get(row).unwrap_or_else(|| panic!("the row of {text:?} is gone"));
        for p in &props {
            let was = &values.iter().find(|(n, _)| *n == p.name).unwrap().1;
            // dates of creation and of edit are the row's own business
            if !matches!(p.kind, PropKind::CreatedTime | PropKind::EditedTime) && r.value(p) != *was {
                wrong.push(format!("{:?} in {:?}: {was:?} became {:?}", text, p.kind, r.value(p)));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn what_is_written_in_an_encrypted_page_never_reaches_the_disk_in_clear() {
    const PASS: &str = "a long passphrase 1";
    for seed in 1..=3u64 {
        let mut r = rng(seed);
        let dir = tempfile::tempdir().unwrap();
        let mut w = open(dir.path());
        let secret = w.create_page(None, "Vault").unwrap();
        w.encrypt_page(&secret, PASS).unwrap();
        let mut pages = vec![secret.clone()];
        let mut tokens: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for step in 0..60 {
            let id = pages[r.below(pages.len())].clone();
            match r.below(8) {
                0 => {
                    if let Ok(new) = w.create_page(Some(&secret), &format!("Child {step}")) {
                        pages.push(new);
                    }
                }
                1 => {
                    let _ = w.rename(&DocId::Page(id), &format!("Name {step}"));
                }
                2 => {
                    if let Ok(new) = w.duplicate_page(&id) {
                        if let Some(t) = tokens.get(&id).cloned() {
                            tokens.insert(new.clone(), t);
                        }
                        pages.push(new);
                    }
                }
                3 => {
                    if id != secret && w.trash_doc(&DocId::Page(id.clone())).is_ok() {
                        let _ = w.restore(&DocId::Page(id));
                    }
                }
                4 => {
                    drop(w);
                    w = open(dir.path());
                    w.unlock_page(&secret, PASS).unwrap();
                    assert!(w.unlock_page(&secret, "not the passphrase").is_err(), "seed {seed}: a wrong one opens");
                    for (pid, ts) in &tokens {
                        assert!(w.unlock_page_if_known(pid), "seed {seed} step {step}: {pid} stays closed");
                        let body = blocks::to_markdown(&w.pages[pid].blocks);
                        for t in ts {
                            assert!(body.contains(t), "seed {seed} step {step}: {t} is gone from {pid}");
                        }
                    }
                }
                _ => {
                    if w.unlock_page_if_known(&id) && w.pages[&id].meta.encrypted {
                        let token = format!("SECRET{seed}X{step}Z");
                        w.pages.get_mut(&id).unwrap().blocks.push(Block::paragraph(&token));
                        w.save_page(&id).unwrap();
                        tokens.entry(id).or_default().push(token);
                    }
                }
            }
            let mut all = BTreeMap::new();
            files(dir.path(), &mut all);
            for (p, b) in &all {
                let text = String::from_utf8_lossy(b);
                assert!(
                    !text.contains(&format!("SECRET{seed}X")),
                    "seed {seed} step {step}: in clear in {}",
                    p.display()
                );
            }
        }
    }
}
