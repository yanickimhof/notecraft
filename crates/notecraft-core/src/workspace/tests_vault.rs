//! Stress tests of encrypted pages: large trees, attachments of every kind, random sequences of
//! operations. After every step each page must hold exactly the same content, and nothing
//! secret may be left in clear.

use super::*;
use std::collections::BTreeMap;

const PASS: &str = "correct horse battery staple";

/// A small reproducible random source, so that a failure can be replayed from its seed.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

const NAMES: [&str; 8] = [
    "Passeport (Mila).pdf",
    "été à l'île.png",
    "scan.png",
    "scan.PNG",
    "bail [2024] v2.pdf",
    "no-extension",
    "a b  c.jpg",
    "relevé & co #3.pdf",
];

/// Add an attachment whose content is unique and recognisable, and return its Markdown.
fn attach(w: &mut Workspace, rng: &mut Rng, n: &mut usize) -> String {
    *n += 1;
    let name = NAMES[rng.below(NAMES.len())];
    let rel = w.add_asset_bytes(name, format!("SECRETFILE-{n}-content").as_bytes()).unwrap();
    let link = if rel.contains([' ', '(', ')']) { format!("<{rel}>") } else { rel.clone() };
    match rng.below(4) {
        0 => format!("![caption {n}]({link})\n"),
        1 => format!("[📎 file {n}]({link})\n"),
        2 => format!("A sentence with [a link {n}]({link}) inside.\n"),
        _ => format!("| Item | File |\n| --- | --- |\n| {n} | [open]({link}) |\n"),
    }
}

/// What a page says, with every link to an attachment replaced by the content behind it.
fn content(w: &Workspace, id: &str) -> String {
    let p = &w.pages[id];
    let mut text = blocks::to_markdown(&p.blocks);
    text.push_str(&format!("\ncover: {})", p.meta.cover));
    let mut files = w.page_attachments(id);
    files.sort_by_key(|f| std::cmp::Reverse(f.len()));
    for f in files {
        let data = w.read_asset(&f).unwrap_or_else(|e| panic!("{f} of {}: {e}", p.meta.title));
        let data = String::from_utf8(data).unwrap();
        // the spelling must be the right one too: a name with spaces goes between angle brackets
        text = text.replace(&format!("cover: {f})"), &format!("cover: {{{data}}})"));
        text = text.replace(&format!("<{f}>"), &format!("{{{data}}}"));
        if !f.contains(' ') {
            text = text.replace(&f, &format!("{{{data}}}"));
        }
    }
    assert!(!text.contains("assets/"), "a link leads nowhere in {}:\n{text}", p.meta.title);
    text
}

/// Every page that is not in the trash for good, opened.
fn check(w: &mut Workspace, model: &BTreeMap<String, String>, step: &str) {
    for (id, want) in model {
        assert!(w.pages.contains_key(id), "{step}: a page vanished");
        if w.is_page_locked(id) {
            w.unlock_page(id, PASS).unwrap_or_else(|e| panic!("{step}: cannot unlock: {e}"));
        }
        assert_eq!(&content(w, id), want, "{step}: page {} changed", w.pages[id].meta.title);
    }
}

fn build(w: &mut Workspace, rng: &mut Rng, n: &mut usize, pages: usize) -> Vec<String> {
    let mut ids: Vec<String> = Vec::new();
    let mut shared = attach(w, rng, n);
    for i in 0..pages {
        let parent = (!ids.is_empty() && rng.below(5) != 0).then(|| ids[rng.below(ids.len())].clone());
        let id = w.create_page(parent.as_deref(), &format!("Page {}", i % 40)).unwrap();
        let mut md = format!("# Title {i}\n\nSECRETTEXT-{i} words.\n\n- [ ] todo\n\n");
        for _ in 0..rng.below(4) {
            md.push_str(&attach(w, rng, n));
            md.push('\n');
        }
        if rng.below(10) == 0 {
            md.push_str(&shared);
        }
        if rng.below(25) == 0 {
            shared = attach(w, rng, n);
            md.push_str(&shared);
        }
        w.pages.get_mut(&id).unwrap().blocks = blocks::from_markdown(&md);
        if rng.below(12) == 0 {
            *n += 1;
            let cover = w.add_asset_bytes("cover.jpg", format!("SECRETFILE-{n}-cover").as_bytes()).unwrap();
            w.pages.get_mut(&id).unwrap().meta.cover = cover;
        }
        w.save_page(&id).unwrap();
        ids.push(id);
    }
    ids
}

fn all_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if e.path().is_dir() {
            all_files(&e.path(), out);
        } else {
            out.push(e.path());
        }
    }
}

/// Files below `dirs` that hold `marker` in clear.
fn holding(dirs: &[&Path], marker: &str) -> Vec<PathBuf> {
    let mut files = Vec::new();
    dirs.iter().for_each(|d| all_files(d, &mut files));
    files.retain(|f| std::fs::read(f).is_ok_and(|b| b.windows(marker.len()).any(|x| x == marker.as_bytes())));
    files
}

#[test]
fn random_operations_never_change_what_a_page_holds() {
    let seeds: u64 = std::env::var("NOTECRAFT_STRESS_SEEDS").ok().and_then(|s| s.parse().ok()).unwrap_or(6);
    for seed in 1..=seeds {
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let (dir, index) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let mut w = Workspace::open_at(dir.path(), index.path().join("i.db")).unwrap();
        let mut n = 0;
        let ids = build(&mut w, &mut rng, &mut n, 30);
        let mut model: BTreeMap<String, String> = ids.iter().map(|i| (i.clone(), content(&w, i))).collect();
        for step in 0..120 {
            let ids: Vec<String> = model.keys().cloned().collect();
            let id = ids[rng.below(ids.len())].clone();
            let doc = DocId::Page(id.clone());
            let op = rng.below(13);
            let at = format!("seed {seed} step {step} op {op}");
            if w.is_page_locked(&id) {
                w.unlock_page(&id, PASS).unwrap();
            }
            match op {
                0 | 1 => {
                    let mut pages = vec![id.clone()];
                    if op == 1 {
                        pages = w.page_tree(&id);
                    }
                    let plain: Vec<String> = pages
                        .iter()
                        .filter(|p| !w.is_encrypted(p))
                        .flat_map(|p| w.page_attachments(p))
                        .filter(|f| !f.ends_with(".ncenc"))
                        .collect();
                    if op == 0 {
                        w.encrypt_page(&id, PASS).unwrap_or_else(|e| panic!("{at}: {e}"));
                    } else {
                        w.encrypt_tree(&id, PASS).unwrap_or_else(|e| panic!("{at}: {e}"));
                    }
                    // a plain file stays only while a page in clear still shows it
                    let shown: Vec<String> =
                        ids.iter().filter(|p| !w.is_encrypted(p)).flat_map(|p| w.page_attachments(p)).collect();
                    for f in plain {
                        assert!(!dir.path().join(&f).exists() || shown.contains(&f), "{at}: {f} left in clear");
                    }
                }
                2 => w.decrypt_page(&id).unwrap_or_else(|e| panic!("{at}: {e}")),
                3 => {
                    w.decrypt_tree(&id, PASS).unwrap_or_else(|e| panic!("{at}: {e}"));
                }
                // add a file to a page, encrypted or not
                4 => {
                    let md =
                        format!("{}\n{}", blocks::to_markdown(&w.pages[&id].blocks), attach(&mut w, &mut rng, &mut n));
                    w.pages.get_mut(&id).unwrap().blocks = blocks::from_markdown(&md);
                    w.save_page(&id).unwrap();
                    model.insert(id.clone(), content(&w, &id));
                    if w.is_encrypted(&id) {
                        let plain: Vec<String> =
                            w.page_attachments(&id).into_iter().filter(|f| !f.ends_with(".ncenc")).collect();
                        assert!(plain.is_empty(), "{at}: left in clear: {plain:?}");
                    }
                }
                // move under another page
                5 => {
                    let other = ids[rng.below(ids.len())].clone();
                    if other != id && !w.descendants(&doc).iter().any(|d| d.id() == other) {
                        match w.move_to(&doc, Some(&other), 0) {
                            Ok(()) if w.is_encrypted(&other) => {
                                for p in w.page_tree(&id) {
                                    assert!(w.is_encrypted(&p), "{at}: in clear inside an encrypted page");
                                }
                            }
                            Ok(()) => {}
                            // refused while the vault is closed, with nothing changed
                            Err(e) => assert!(e.to_string().contains("unlock"), "{at}: {e}"),
                        }
                    }
                }
                6 => w.rename(&doc, &format!("Renamed {step} é (x)")).unwrap_or_else(|e| panic!("{at}: {e}")),
                7 => {
                    let inside = w.pages[&id].meta.parent.clone().is_some_and(|p| w.is_encrypted(&p));
                    match w.duplicate_page(&id) {
                        Ok(copy) => {
                            assert_eq!(w.is_encrypted(&copy), w.is_encrypted(&id) || inside, "{at}");
                            model.insert(copy.clone(), content(&w, &copy));
                        }
                        Err(e) => assert!(e.to_string().contains("unlock"), "{at}: {e}"),
                    }
                }
                8 => w.lock_vault(),
                // close the app and open the workspace again
                9 => {
                    drop(w);
                    w = Workspace::open_at(dir.path(), index.path().join("i.db")).unwrap();
                }
                10 => {
                    w.trash_doc(&doc).unwrap_or_else(|e| panic!("{at}: {e}"));
                    w.restore(&doc).unwrap_or_else(|e| panic!("{at}: {e}"));
                }
                // a new sub-page with a file
                11 => match w.create_page(Some(&id), &format!("New {step}")) {
                    Ok(new) => {
                        assert_eq!(w.is_encrypted(&new), w.is_encrypted(&id), "{at}: did not follow its parent");
                        let md = format!("SECRETTEXT new\n\n{}", attach(&mut w, &mut rng, &mut n));
                        w.pages.get_mut(&new).unwrap().blocks = blocks::from_markdown(&md);
                        w.save_page(&new).unwrap();
                        model.insert(new.clone(), content(&w, &new));
                    }
                    Err(e) => assert!(e.to_string().contains("unlock"), "{at}: {e}"),
                },
                _ => w.reload().unwrap(),
            }
            check(&mut w, &model, &at);
        }
    }
}

#[test]
fn a_large_tree_is_encrypted_without_a_trace_left_and_comes_back_whole() {
    let mut rng = Rng(42);
    let (dir, index) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut w = Workspace::open_at(dir.path(), index.path().join("i.db")).unwrap();
    let mut n = 0;
    let top = w.create_page(None, "Vault").unwrap();
    let ids = build(&mut w, &mut rng, &mut n, 150);
    for id in &ids {
        if w.parent(&DocId::Page(id.clone())).is_none() {
            w.move_to(&DocId::Page(id.clone()), Some(&top), 0).unwrap();
        }
    }
    let model: BTreeMap<String, String> = ids.iter().map(|i| (i.clone(), content(&w, i))).collect();
    crate::backup::run_backup(&w.root, &w.snapshot_dir()).unwrap();
    let snapshots = w.snapshot_dir();
    assert!(!holding(&[dir.path(), &snapshots], "SECRETFILE").is_empty(), "the check sees plain files");

    let preview = w.encryption_preview(&top, true);
    assert_eq!(preview.pages.len(), 151);
    assert!(preview.shared.is_empty(), "everything is inside the tree: {:?}", preview.shared);
    // passages kept for the search by meaning
    for pending in w.semantic_scan("m") {
        let vectors = vec![vec![1.0, 0.0]; pending.passages.len()];
        w.semantic_store("m", &pending, vectors);
    }
    assert!(!holding(&[index.path()], "SECRETTEXT").is_empty(), "the check sees the index");
    w.encrypt_tree(&top, PASS).unwrap();
    crate::backup::run_backup(&w.root, &w.snapshot_dir()).unwrap();
    for marker in ["SECRETTEXT", "SECRETFILE"] {
        let left = holding(&[dir.path(), &snapshots, index.path()], marker);
        assert!(left.is_empty(), "{marker} left in clear in {left:?}");
    }
    // an export made while the pages are locked holds nothing secret
    w.lock_vault();
    let export = tempfile::tempdir().unwrap();
    crate::import_export::export_workspace(&w, export.path()).unwrap();
    let left = holding(&[export.path()], "SECRET");
    assert!(left.is_empty(), "an export of a locked workspace leaks: {left:?}");

    drop(w);
    let mut w = Workspace::open_at(dir.path(), index.path().join("i2.db")).unwrap();
    check(&mut w, &model, "reopened");
    w.decrypt_tree(&top, PASS).unwrap();
    check(&mut w, &model, "decrypted");
}

#[test]
fn a_file_used_elsewhere_survives_whatever_the_spelling() {
    let (dir, mut w) = {
        let dir = tempfile::tempdir().unwrap();
        let w = Workspace::open(dir.path()).unwrap();
        (dir, w)
    };
    let names = ["l'été: bail (1).pdf", "a b.pdf", "plain.pdf", "cover.jpg", "row.pdf", "inline.pdf"];
    let rels: Vec<String> = names.iter().map(|n| w.add_asset_bytes(n, n.as_bytes()).unwrap()).collect();
    let secret = w.create_page(None, "Secret").unwrap();
    let md: String = rels.iter().map(|r| format!("[📎 f](<{r}>)\n\n")).collect();
    w.pages.get_mut(&secret).unwrap().blocks = blocks::from_markdown(&md);
    w.save_page(&secret).unwrap();

    // other places that use the same files
    let other = w.create_page(None, "Other").unwrap();
    let md = format!(
        "[📎 q](<{}>)\n\n[📎 p]({})\n\n```\nsee {}\n```\n\nA [link]({}) here.\n",
        rels[0],
        rels[1].replace(' ', "%20"),
        rels[2],
        rels[5]
    );
    w.pages.get_mut(&other).unwrap().blocks = blocks::from_markdown(&md);
    w.pages.get_mut(&other).unwrap().meta.cover = rels[3].clone();
    w.save_page(&other).unwrap();
    let db = w.create_database(None, "Files").unwrap();
    let prop = w.add_property(&db, "Doc", PropKind::Text).unwrap();
    let row = w.add_row(&db, None, "r").unwrap();
    let name = w.dbs[&db].schema.properties.iter().find(|p| p.id == prop).unwrap().name.clone();
    w.dbs.get_mut(&db).unwrap().rows.get_mut(&row).unwrap().meta.properties.insert(name, rels[4].clone().into());
    w.save_row(&db, &row).unwrap();

    w.encrypt_page(&secret, PASS).unwrap();
    for (rel, name) in rels.iter().zip(names) {
        assert_eq!(std::fs::read(dir.path().join(rel)).ok(), Some(name.as_bytes().to_vec()), "{name} was removed");
    }
}

#[test]
fn damage_wrong_passphrase_and_protected_pages_change_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let mut w = Workspace::open(dir.path()).unwrap();
    let mut rng = Rng(7);
    let mut n = 0;
    let top = w.create_page(None, "Top").unwrap();
    let child = w.create_page(Some(&top), "Child").unwrap();
    for id in [&top, &child] {
        let md = attach(&mut w, &mut rng, &mut n);
        w.pages.get_mut(id).unwrap().blocks = blocks::from_markdown(&md);
        w.save_page(id).unwrap();
    }
    let snapshot = |root: &Path| {
        let mut files = Vec::new();
        all_files(root, &mut files);
        files.sort();
        files.into_iter().map(|f| (f.clone(), std::fs::read(f).unwrap())).collect::<Vec<_>>()
    };

    // a protected page inside the tree: nothing at all is encrypted
    w.set_locked(&DocId::Page(child.clone()), true).unwrap();
    let before = snapshot(dir.path());
    assert!(w.encrypt_tree(&top, PASS).is_err());
    assert_eq!(snapshot(dir.path()), before);
    w.set_locked(&DocId::Page(child.clone()), false).unwrap();

    w.encrypt_tree(&top, PASS).unwrap();
    let model: BTreeMap<String, String> = [&top, &child].iter().map(|i| ((*i).clone(), content(&w, i))).collect();
    w.lock_vault();
    let before = snapshot(dir.path());
    assert!(w.unlock_page(&top, "wrong passphrase").is_err());
    assert!(w.decrypt_tree(&top, "wrong passphrase").is_err());
    assert!(w.encrypt_page(&child, "another passphrase").is_err());
    assert_eq!(snapshot(dir.path()), before, "a wrong passphrase writes nothing");

    // a damaged attachment: decryption stops, the page keeps its link and the rest
    w.unlock_page(&child, PASS).unwrap();
    let sealed = w.page_attachments(&child).remove(0);
    let good = std::fs::read(dir.path().join(&sealed)).unwrap();
    let mut bad = good.clone();
    *bad.last_mut().unwrap() ^= 1;
    std::fs::write(dir.path().join(&sealed), &bad).unwrap();
    assert!(w.read_asset(&sealed).is_err(), "damage is detected, never silently misread");
    let page = std::fs::read(w.pages[&child].path.clone().unwrap()).unwrap();
    assert!(w.decrypt_page(&child).is_err());
    assert!(w.is_encrypted(&child));
    assert_eq!(std::fs::read(w.pages[&child].path.clone().unwrap()).unwrap(), page);
    std::fs::write(dir.path().join(&sealed), &good).unwrap();
    check(&mut w, &model, "repaired");
}

#[test]
fn what_joins_an_encrypted_page_is_encrypted_and_mentions_follow() {
    let dir = tempfile::tempdir().unwrap();
    let mut w = Workspace::open(dir.path()).unwrap();
    let top = w.create_page(None, "Top").unwrap();
    let target = w.create_page(None, "Budget").unwrap();
    let loose = w.create_page(None, "Loose").unwrap();
    let below = w.create_page(Some(&loose), "Below").unwrap();
    for id in [&top, &loose, &below] {
        w.pages.get_mut(id).unwrap().blocks = blocks::from_markdown("SECRETTEXT see [[Budget]]\n");
        w.save_page(id).unwrap();
    }
    w.encrypt_page(&top, PASS).unwrap();

    let child = w.create_page(Some(&top), "Born inside").unwrap();
    assert!(w.is_encrypted(&child));
    w.move_to(&DocId::Page(loose.clone()), Some(&top), 0).unwrap();
    assert!(w.is_encrypted(&loose) && w.is_encrypted(&below));
    assert!(holding(&[dir.path()], "SECRETTEXT").is_empty());

    // closed vault: mentions cannot follow, and nothing may join
    w.lock_vault();
    let other = w.create_page(None, "Other").unwrap();
    assert!(w.create_page(Some(&top), "Refused").is_err());
    assert!(w.move_to(&DocId::Page(other.clone()), Some(&top), 0).is_err());
    assert_eq!(w.pages[&other].meta.parent, None);

    w.unlock_page(&top, PASS).unwrap();
    w.rename(&DocId::Page(target), "Money").unwrap();
    for id in [&top, &loose, &below] {
        w.unlock_page(id, PASS).unwrap();
        let md = blocks::to_markdown(&w.pages[id].blocks);
        assert!(md.contains("[[Money]]"), "mention did not follow in {}: {md:?}", w.pages[id].meta.title);
    }
}

#[test]
fn an_old_version_of_an_encrypted_page_still_opens_its_files() {
    let dir = tempfile::tempdir().unwrap();
    let mut w = Workspace::open(dir.path()).unwrap();
    let mut rng = Rng(9);
    let mut n = 0;
    let id = w.create_page(None, "Papers").unwrap();
    let first = attach(&mut w, &mut rng, &mut n);
    w.pages.get_mut(&id).unwrap().blocks = blocks::from_markdown(&first);
    w.save_page(&id).unwrap();
    w.encrypt_page(&id, PASS).unwrap();
    let before = content(&w, &id);
    let snap = crate::backup::run_backup(&w.root, &w.snapshot_dir()).unwrap().expect("a backup");
    w.pages.get_mut(&id).unwrap().blocks = blocks::from_markdown("nothing left\n");
    w.save_page(&id).unwrap();
    w.restore_snapshot(&snap.id).unwrap();
    if w.is_page_locked(&id) {
        w.unlock_page(&id, PASS).unwrap();
    }
    assert_eq!(content(&w, &id), before);
}

#[test]
fn unlocking_an_open_page_keeps_its_newer_text_and_one_passphrase_rules() {
    let dir = tempfile::tempdir().unwrap();
    let mut w = Workspace::open(dir.path()).unwrap();
    let a = w.create_page(None, "A").unwrap();
    let b = w.create_page(None, "B").unwrap();
    w.encrypt_page(&a, PASS).unwrap();
    assert!(w.encrypt_page(&b, "a second passphrase").is_err(), "one passphrase per workspace");
    w.lock_vault();
    w.unlock_page(&a, PASS).unwrap();
    w.pages.get_mut(&a).unwrap().blocks = blocks::from_markdown("newer text\n");
    w.save_page(&a).unwrap();
    w.unlock_page(&a, PASS).unwrap();
    assert_eq!(blocks::to_markdown(&w.pages[&a].blocks).trim(), "newer text");
    assert!(w.unlock_page(&a, "a second passphrase").is_err());
    assert!(w.encrypt_page(&b, "a second passphrase").is_err());
}

#[test]
fn links_are_written_back_as_they_were() {
    let dir = tempfile::tempdir().unwrap();
    let mut w = Workspace::open(dir.path()).unwrap();
    let a = w.add_asset_bytes("image.png", b"a").unwrap();
    let b = w.add_asset_bytes("image.png", b"b").unwrap();
    assert!(b.contains(' '), "{b}");
    let id = w.create_page(None, "P").unwrap();
    w.pages.get_mut(&id).unwrap().blocks = blocks::from_markdown(&format!(
        "![]({a})\n\n![](<{b}>)\n\n- ![](<{b}>)\n\nsee [x](<{b}>)\n\n| A |\n| --- |\n| [y](<{b}>) |\n"
    ));
    w.save_page(&id).unwrap();
    let path = w.pages[&id].path.clone().unwrap();
    let body = |p: &Path| crate::frontmatter::split(&std::fs::read_to_string(p).unwrap()).1.to_string();
    let was = body(&path);
    w.encrypt_page(&id, PASS).unwrap();
    w.decrypt_page(&id).unwrap();
    assert_eq!(body(&path), was);
}

#[test]
fn a_link_spelled_with_percent_is_encrypted_too() {
    let dir = tempfile::tempdir().unwrap();
    let mut w = Workspace::open(dir.path()).unwrap();
    let rel = w.add_asset_bytes("my scan.pdf", b"SECRETFILE").unwrap();
    let id = w.create_page(None, "P").unwrap();
    let md = format!("see [x]({})\n", rel.replace(' ', "%20"));
    w.pages.get_mut(&id).unwrap().blocks = blocks::from_markdown(&md);
    w.save_page(&id).unwrap();
    w.encrypt_page(&id, PASS).unwrap();
    assert!(holding(&[dir.path()], "SECRETFILE").is_empty());
    w.decrypt_page(&id).unwrap();
    let file = w.page_attachments(&id).remove(0);
    assert_eq!(w.read_asset(&file).unwrap(), b"SECRETFILE");
    assert!(blocks::to_markdown(&w.pages[&id].blocks).contains(&blocks::link_target(&file)));
}
