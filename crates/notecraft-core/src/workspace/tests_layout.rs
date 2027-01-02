//! The folder layout (format 2) and the upgrade from format 1.

use super::*;

fn open(dir: &Path) -> Workspace {
    Workspace::open_at(dir.join("notes"), dir.join("data").join("index.sqlite")).unwrap()
}

fn put(root: &Path, rel: &str, text: &str) {
    let p = root.join(rel);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, text).unwrap();
}

fn page(id: &str, title: &str, parent: Option<&str>, body: &str) -> String {
    let parent = parent.unwrap_or("null");
    format!(
        "---\nformat: 1\nid: {id}\ntitle: {title}\ncreated: 2026-01-01T10:00:00Z\nupdated: 2026-01-01T10:00:00Z\nparent: {parent}\norder: 1.0\n---\n\n{body}\n"
    )
}

/// Every file below `dir` with its bytes.
fn all(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
        for e in fs::read_dir(dir).unwrap().flatten() {
            if e.path().is_dir() {
                walk(root, &e.path(), out);
            } else {
                out.insert(rel_string(root, &e.path()), fs::read(e.path()).unwrap());
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(dir, dir, &mut out);
    out
}

fn old_workspace(root: &Path) {
    put(root, "assets/photo 1.png", "png");
    put(root, "pages/home-aaa.md", &page("aaa", "Home", None, "![a](<assets/photo 1.png>)"));
    put(
        root,
        "pages/lease-bbb.md",
        &page("bbb", "Lease", Some("aaa"), "[📎 p](<assets/photo 1.png>)\n\n`](assets/x)`"),
    );
    put(root, "pages/lease-ccc.md", &page("ccc", "Lease", Some("aaa"), "second page, same title"));
    put(root, "pages/deep-ddd.md", &page("ddd", "Deep", Some("bbb"), "![a](<assets/photo 1.png>)"));
    put(root, "pages/lease-bbb (conflicted copy 2026).md", &page("bbb", "Lease", Some("aaa"), "other version"));
    put(root, "pages/broken.md", "---\n: [\n---\nnot yaml");
    put(root, "pages/.DS_Store", "finder");
}

#[test]
fn an_old_workspace_is_upgraded_without_losing_anything() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("notes");
    old_workspace(&root);
    let before = all(&root);

    let w = open(tmp.path());
    assert!(w.ensure_format_writable().is_ok(), "{:?}", w.warnings);
    assert_eq!(w.pages.len(), 4);
    let after = all(&root);
    // every note file is still there, plus the format marker
    assert!(after.contains_key(".notecraft/format"));
    assert_eq!(after.len(), before.len() + 1, "{:?}", after.keys());
    for f in [
        "pages/Home.md",
        "pages/Home/Lease.md",
        "pages/Home/Lease 2.md",
        "pages/Home/Lease/Deep.md",
        "pages/broken.md",
        "pages/lease-bbb (conflicted copy 2026).md",
        "pages/.DS_Store",
    ] {
        assert!(after.contains_key(f), "{f} is missing: {:?}", after.keys());
    }
    let deep = String::from_utf8(after["pages/Home/Lease/Deep.md"].clone()).unwrap();
    assert!(deep.contains("![a](<../../../assets/photo 1.png>)") && deep.starts_with("---\nformat: 2\n"), "{deep}");
    let lease = String::from_utf8(after["pages/Home/Lease.md"].clone()).unwrap();
    assert!(lease.contains("`](assets/x)`"), "code is left alone: {lease}");
    assert!(matches!(&w.pages["ddd"].blocks[0].kind, BlockKind::Image { path } if path == "assets/photo 1.png"));
    assert_eq!(w.conflicts.len(), 1);
    assert!(!root.join(".layout-upgrade").exists());

    // the copy made first holds the notes as they were
    let copies = tmp.path().join("data").join("upgrades");
    let copy = fs::read_dir(&copies).unwrap().flatten().next().unwrap().path();
    for (rel, bytes) in &before {
        assert_eq!(&fs::read(copy.join(rel)).unwrap(), bytes, "{rel}");
    }
    drop(w);

    // opening again changes nothing
    let _w = open(tmp.path());
    assert_eq!(all(&root), after);
    assert_eq!(fs::read_dir(&copies).unwrap().count(), 1);
}

#[test]
fn an_interrupted_upgrade_is_undone_first() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("notes");
    old_workspace(&root);
    // stopped after the old pages were set aside and half-built ones put in their place
    fs::create_dir_all(root.join(".layout-upgrade/old")).unwrap();
    fs::rename(root.join("pages"), root.join(".layout-upgrade/old/pages")).unwrap();
    put(&root, "pages/Home.md", "half");

    let w = open(tmp.path());
    assert_eq!(w.pages.len(), 4, "{:?}", w.warnings);
    assert!(root.join("pages/Home/Lease/Deep.md").is_file());
    assert!(!root.join(".layout-upgrade").exists());
}

#[cfg(unix)]
#[test]
fn a_failed_upgrade_leaves_the_notes_untouched_and_read_only() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("notes");
    old_workspace(&root);
    std::os::unix::fs::symlink(tmp.path(), root.join("pages/link")).unwrap();
    let before = fs::read(root.join("pages/lease-bbb.md")).unwrap();

    let mut w = open(tmp.path());
    assert!(w.warnings.iter().any(|x| x.starts_with(crate::UPGRADE_FAILED)), "{:?}", w.warnings);
    assert!(w.create_page(None, "New").is_err());
    assert!(w.reload().is_ok());
    assert!(w.create_page(None, "New").is_err());
    assert_eq!(fs::read(root.join("pages/lease-bbb.md")).unwrap(), before);
}

#[test]
fn the_folders_follow_renames_and_moves() {
    let tmp = tempfile::tempdir().unwrap();
    let mut w = open(tmp.path());
    let root = w.root.clone();
    let a = w.create_page(None, "Alpha").unwrap();
    let b = w.create_page(Some(&a), "Beta").unwrap();
    let c = w.create_page(Some(&b), "Gamma").unwrap();
    let png = tmp.path().join("p.png");
    fs::write(&png, "png").unwrap();
    let asset = w.add_asset(&png).unwrap();
    w.pages.get_mut(&c).unwrap().blocks.push(Block::new(BlockKind::Image { path: asset.clone() }, "i"));
    w.save_page(&c).unwrap();
    assert!(root.join("pages/Alpha/Beta/Gamma.md").is_file());

    w.rename(&DocId::Page(a.clone()), "alpha").unwrap(); // only the case changes
    assert!(w.pages[&c].path.as_ref().unwrap().is_file());
    w.rename(&DocId::Page(a.clone()), "Home").unwrap();
    assert!(root.join("pages/Home/Beta/Gamma.md").is_file() && !root.join("pages/alpha").exists());

    w.move_to(&DocId::Page(b.clone()), None, 0).unwrap();
    assert!(root.join("pages/Beta/Gamma.md").is_file(), "{:?}", all(&root).keys());
    assert!(!root.join("pages/Home").exists(), "an empty folder goes away");
    let text = fs::read_to_string(root.join("pages/Beta/Gamma.md")).unwrap();
    assert!(text.contains(&format!("](../../{asset})")), "{text}");

    // saving a moved page again is not mistaken for an outside change
    w.save_page(&c).unwrap();
    assert!(w.conflicts.is_empty());
    let other = w.create_page(None, "Beta").unwrap();
    assert!(w.pages[&other].path.as_ref().unwrap().ends_with("Beta 2.md"));
    drop(w);
    let w = open(tmp.path());
    assert_eq!(w.pages.len(), 4);
    assert!(w.conflicts.is_empty() && w.warnings.is_empty(), "{:?}", w.warnings);
}

#[test]
fn tildes_at_the_start_of_a_line_do_not_hide_the_links_after_them() {
    let out = crate::layout::to_disk("~~~~<u>title</u>\n\n![](assets/a.png)\n", 2);
    assert!(out.contains("](../../assets/a.png)"), "{out}");
}
