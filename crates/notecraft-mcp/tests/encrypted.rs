//! An encrypted page seen by the MCP server while the vault is closed, which is always the case
//! for the server: it never knows the passphrase. Reading tools must show nothing in clear,
//! tools that change the text must refuse, and the sealed body must stay the same byte for byte
//! whatever the client does. Data is made up for the test.
#![allow(clippy::unwrap_used)]

use notecraft_core::{blocks, vault};
use notecraft_mcp::{Policy, Server};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

const PASS: &str = "test passphrase, not a real one";
const SECRET: &str = "QUOKKA-SEALED-9021";

fn call(s: &mut Server, name: &str, args: Value) -> (bool, String) {
    let r = s
        .handle(json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": name, "arguments": args}}))
        .expect("a tools/call always gets a reply");
    let res = &r["result"];
    if res.is_null() {
        return (true, r["error"].to_string());
    }
    (res["isError"].as_bool().unwrap_or(true), res["content"][0]["text"].as_str().unwrap_or("").to_string())
}

fn files(d: &Path) -> Vec<PathBuf> {
    let mut v = Vec::new();
    for e in std::fs::read_dir(d).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            v.extend(files(&p));
        } else {
            v.push(p);
        }
    }
    v
}

/// The armored part of a page file: what the passphrase protects.
fn sealed_part(file: &Path) -> String {
    let text = std::fs::read_to_string(file).unwrap();
    let start = text.find(vault::BEGIN).expect("the page is encrypted on disk");
    let end = text.find(vault::END).unwrap() + vault::END.len();
    text[start..end].to_string()
}

#[test]
fn an_encrypted_page_stays_sealed_whatever_the_client_asks() {
    let dir = tempfile::tempdir().unwrap();
    let notes = dir.path().join("notes");
    let index = dir.path().join("index/index.db");
    let out = dir.path().join("export");
    let attachment = dir.path().join("note.pdf");
    std::fs::write(&attachment, b"%PDF-1.4 test attachment").unwrap();
    let policy = || Policy { allow_delete: true, files_roots: vec![dir.path().to_path_buf()], ..Policy::default() };

    // the page is written and encrypted in the app (the server never sees its text in clear)
    let body = format!("{SECRET} first line\n\nsecond paragraph\n");
    let id = {
        let mut s = Server::open_at(&notes, &index, policy()).unwrap();
        let id = s.ws.create_page(None, "Vault").unwrap();
        s.ws.pages.get_mut(&id).unwrap().blocks = blocks::from_markdown(&body);
        s.ws.save_page(&id).unwrap();
        let n = s.ws.create_page(None, "Neighbour").unwrap();
        s.ws.pages.get_mut(&n).unwrap().blocks = blocks::from_markdown("see [[Vault]]\n");
        s.ws.save_page(&n).unwrap();
        s.ws.encrypt_page(&id, PASS).unwrap();
        id
    };
    let want = {
        let mut s = Server::open_at(&notes, &index, policy()).unwrap();
        s.ws.unlock_page(&id, PASS).unwrap();
        blocks::to_markdown(&s.ws.pages[&id].blocks)
    };
    assert!(want.contains(SECRET));

    // a new server process: the vault is closed
    let mut s = Server::open_at(&notes, &index, policy()).unwrap();
    assert!(s.ws.is_page_locked(&id));
    let file = s.ws.pages[&id].path.clone().unwrap();
    let sealed = sealed_part(&file);
    let still_sealed = |s: &Server, step: &str| {
        let file = s.ws.pages[&id].path.clone().unwrap();
        assert_eq!(sealed_part(&file), sealed, "{step}: the sealed body changed");
    };

    for (tool, args) in [
        ("get_page", json!({"page": "Vault"})),
        ("get_blocks", json!({"page": "Vault"})),
        ("search", json!({"query": SECRET})),
        ("search", json!({"query": "second paragraph"})),
        ("list_pages", json!({})),
        ("recent_pages", json!({})),
        ("backlinks", json!({"page": "Vault"})),
    ] {
        let (_, text) = call(&mut s, tool, args);
        assert!(!text.contains(SECRET) && !text.contains("second paragraph"), "{tool} shows the text: {text}");
    }

    for (tool, args) in [
        ("update_page", json!({"page": "Vault", "markdown": "appended"})),
        ("update_page", json!({"page": "Vault", "markdown": "replaced", "mode": "replace"})),
        ("replace_text", json!({"page": "Vault", "old": "first", "new": "x"})),
        ("append_blocks", json!({"page": "Vault", "blocks": [{"type": "text", "text": "new"}]})),
        ("insert_blocks", json!({"page": "Vault", "index": 0, "blocks": [{"type": "text", "text": "new"}]})),
        ("update_block", json!({"page": "Vault", "index": 0, "text": "x"})),
        ("move_block", json!({"page": "Vault", "index": 0, "to": 1})),
        ("delete_block", json!({"page": "Vault", "index": 0})),
        ("add_attachment", json!({"path": attachment, "page": "Vault"})),
        ("duplicate_page", json!({"page": "Vault"})),
        ("create_page", json!({"title": "Child", "parent": "Vault", "markdown": "child text"})),
    ] {
        let (err, text) = call(&mut s, tool, args.clone());
        assert!(err, "{tool} {args} was accepted on a locked encrypted page: {text}");
        still_sealed(&s, tool);
    }
    assert!(!s.ws.pages.values().any(|p| p.meta.title == "Child" || p.meta.title.starts_with("Vault (")));

    let (err, text) = call(&mut s, "export_markdown", json!({"destination": out, "page": "Vault"}));
    assert!(!err, "{text}");
    still_sealed(&s, "export_markdown");

    // what only touches the front matter goes through; the body stays sealed
    for (tool, args) in [
        ("rename_page", json!({"page": "Vault", "title": "Vault 2"})),
        ("set_icon", json!({"page": "Vault 2", "icon": "🔑"})),
        ("set_favorite", json!({"page": "Vault 2", "favorite": true})),
        ("set_reminder", json!({"page": "Vault 2", "when": "2030-01-01 10:00"})),
        ("move_page", json!({"page": "Vault 2", "parent": "Neighbour"})),
        ("trash_page", json!({"page": "Vault 2"})),
        ("restore_page", json!({"page": "Vault 2"})),
        ("lock_page", json!({"page": "Vault 2"})),
    ] {
        let (err, text) = call(&mut s, tool, args.clone());
        assert!(!err, "{tool} {args} was refused on a locked encrypted page: {text}");
        still_sealed(&s, tool);
    }
    let meta = &s.ws.pages[&id].meta;
    assert!(meta.encrypted && meta.locked && meta.favorite);
    assert_eq!((meta.title.as_str(), meta.icon.as_str()), ("Vault 2", "🔑"));
    assert_eq!(meta.reminder, "2030-01-01 10:00");
    let neighbour = s.ws.pages.iter().find(|(_, p)| p.meta.title == "Neighbour").map(|(k, _)| k.clone());
    assert_eq!(meta.parent, neighbour);
    assert!(!s.ws.is_trashed(&notecraft_core::DocId::Page(id.clone())));
    drop(s);

    // nothing in clear anywhere: notes, index, snapshots, export. The journal is left out: it
    // records the client's own words (here the search query), never a page body.
    for f in files(dir.path()) {
        if f.file_name().is_some_and(|n| n == "audit.jsonl") {
            continue;
        }
        let bytes = std::fs::read(&f).unwrap();
        for word in [SECRET.as_bytes(), b"second paragraph".as_slice()] {
            assert!(!bytes.windows(word.len()).any(|w| w == word), "text in clear in {}", f.display());
        }
    }

    // and the page still opens with its passphrase, unchanged
    let mut s = Server::open_at(&notes, &index, policy()).unwrap();
    s.ws.unlock_page(&id, PASS).unwrap();
    assert_eq!(blocks::to_markdown(&s.ws.pages[&id].blocks), want);
}
