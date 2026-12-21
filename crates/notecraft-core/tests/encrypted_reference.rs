//! Reference files of the encrypted format, written once with the production cost
//! (Argon2id m=65536 t=3 p=1): a page (`.md`) and its attachment (`.ncenc`) in
//! `tests/fixtures/encrypted-v1`. Whatever changes in the code, these files must keep opening
//! with their passphrase, or the pages people have encrypted would be lost. The content and the
//! passphrase are made up for the test. Never regenerate these files to make this test pass.
#![allow(clippy::unwrap_used)]

use notecraft_core::{blocks, vault, Workspace};
use std::path::{Path, PathBuf};

const PASS: &str = "reference passphrase for tests";
const PAGE_ID: &str = "mxxs832mlav9";
const ATTACHMENT: &str = "assets/enc-mxxs840elave.pdf.ncenc";
const ATTACHMENT_CONTENT: &[u8] = b"%PDF-1.4 reference attachment for tests\n";

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/encrypted-v1")
}

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            copy_tree(&p, &to.join(e.file_name()));
        } else {
            std::fs::copy(&p, to.join(e.file_name())).unwrap();
        }
    }
}

fn armored(page: &str) -> &str {
    &page[page.find(vault::BEGIN).unwrap()..]
}

#[test]
fn the_reference_files_use_the_production_cost() {
    let page = std::fs::read_to_string(fixture().join("pages/Reference page.md")).unwrap();
    assert!(page.contains("encrypted: true"));
    assert!(armored(&page).lines().nth(1) == Some("v1 argon2id m=65536 t=3 p=1"));
    let file = std::fs::read(fixture().join(ATTACHMENT)).unwrap();
    assert!(file.starts_with(b"NCFILE1\nargon2id m=65536 t=3 p=1\n"));
}

#[test]
fn the_reference_page_and_attachment_open_with_their_passphrase() {
    let page = std::fs::read_to_string(fixture().join("pages/Reference page.md")).unwrap();
    let (text, key) = vault::open(PASS, armored(&page)).unwrap();
    assert!(text.contains("Reference text for the format test: accents été, emoji 🔑."), "{text}");
    assert!(text.contains("- first item\n- second item"), "{text}");
    assert!(text.contains(ATTACHMENT), "the page links to its encrypted attachment: {text}");
    assert!(vault::open("wrong passphrase", armored(&page)).is_err());

    let sealed = std::fs::read(fixture().join(ATTACHMENT)).unwrap();
    assert!(key.fits_file(&sealed), "the page key opens its attachment");
    let (name, content) = key.open_file(&sealed).unwrap();
    assert_eq!(name, "reference attachment.pdf");
    assert_eq!(content, ATTACHMENT_CONTENT);
    let (_, again) = vault::VaultKey::for_file(PASS, &sealed).unwrap().open_file(&sealed).unwrap();
    assert_eq!(again, ATTACHMENT_CONTENT);
    assert!(vault::VaultKey::for_file("wrong passphrase", &sealed).unwrap().open_file(&sealed).is_err());
}

#[test]
fn a_workspace_holding_the_reference_files_unlocks_them() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("notes");
    copy_tree(&fixture(), &root);
    let page_file = root.join("pages/Reference page.md");
    let before = std::fs::read(&page_file).unwrap();

    let mut w = Workspace::open_at(&root, dir.path().join("index/index.db")).unwrap();
    assert!(w.is_encrypted(PAGE_ID) && w.is_page_locked(PAGE_ID));
    assert!(w.unlock_page(PAGE_ID, "wrong passphrase").is_err());
    assert_eq!(std::fs::read(&page_file).unwrap(), before, "a wrong passphrase changes nothing");

    w.unlock_page(PAGE_ID, PASS).unwrap();
    let text = blocks::to_markdown(&w.pages[PAGE_ID].blocks);
    assert!(text.contains("Reference text for the format test: accents été, emoji 🔑."), "{text}");
    assert!(text.contains("second item"), "{text}");
    assert_eq!(w.page_attachments(PAGE_ID), vec![ATTACHMENT.to_string()]);
    assert_eq!(w.read_asset(ATTACHMENT).unwrap(), ATTACHMENT_CONTENT);
}

#[test]
fn new_pages_are_still_sealed_with_the_production_cost() {
    let key = vault::VaultKey::new("another test passphrase").unwrap();
    let sealed = key.seal("text").unwrap();
    assert_eq!(sealed.lines().nth(1), Some("v1 argon2id m=65536 t=3 p=1"));
    assert!(key.seal_file("a.pdf", b"x").unwrap().starts_with(b"NCFILE1\nargon2id m=65536 t=3 p=1\n"));
}
