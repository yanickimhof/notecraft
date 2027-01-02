//! A server limited to one page must not reach the rest, whatever way round it is asked.
#![allow(clippy::unwrap_used)]

use notecraft_mcp::{Policy, Server};
use serde_json::{Value, json};
use std::path::Path;

fn call(s: &mut Server, name: &str, args: Value) -> (bool, String) {
    let r = s
        .handle(json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":name,"arguments":args}}))
        .unwrap();
    let failed = r.get("error").is_some() || r["result"]["isError"].as_bool().unwrap_or(false);
    (failed, r["result"]["content"][0]["text"].as_str().map_or_else(|| r.to_string(), str::to_string))
}

fn ok(s: &mut Server, name: &str, args: Value) -> String {
    let (failed, text) = call(s, name, args);
    assert!(!failed, "{name}: {text}");
    text
}

fn refused(s: &mut Server, name: &str, args: Value) -> String {
    let (failed, text) = call(s, name, args);
    assert!(failed, "{name} should be refused: {text}");
    text
}

fn open(root: &Path, index: &str, policy: Policy) -> Server {
    Server::open_at(&root.join("notes"), &root.join(index).join("i.db"), policy).unwrap()
}

fn everything() -> Policy {
    Policy { allow_delete: true, ..Policy::default() }
}

fn scoped() -> Policy {
    Policy { scope: vec!["Public".into()], ..Policy::default() }
}

fn setup() -> tempfile::TempDir {
    let d = tempfile::tempdir().unwrap();
    let mut s = open(d.path(), "a", everything());
    ok(&mut s, "create_page", json!({"title": "Public", "markdown": "hello"}));
    ok(&mut s, "create_page", json!({"title": "Private", "markdown": "kept apart, see [[Public]]"}));
    ok(&mut s, "create_database", json!({"title": "Pay", "properties": [{"name": "Sum", "type": "number"}]}));
    ok(&mut s, "add_row", json!({"database": "Pay", "title": "One", "properties": {"Sum": 7}}));
    ok(&mut s, "create_database", json!({"title": "Mine", "parent": "Public"}));
    ok(&mut s, "add_row", json!({"database": "Mine", "title": "Task"}));
    d
}

#[test]
fn the_file_tools_stay_out_of_the_notes_folder() {
    let d = setup();
    let mut s = open(d.path(), "b", scoped());
    let private = d.path().join("notes/pages/Private.md");
    refused(&mut s, "import_markdown", json!({"path": private, "parent": "Public"}));
    refused(&mut s, "add_attachment", json!({"path": private, "page": "Public"}));
    ok(&mut s, "create_page", json!({"title": "Private", "parent": "Public", "markdown": "other text"}));
    let id =
        s.ws.pages.values().find(|p| p.meta.title == "Private" && p.meta.parent.is_some()).unwrap().meta.id.clone();
    let before = std::fs::read_to_string(&private).unwrap();
    refused(&mut s, "export_markdown", json!({"page": id, "destination": d.path().join("notes/pages")}));
    assert_eq!(std::fs::read_to_string(&private).unwrap(), before);
}

#[test]
fn notes_are_not_imported_into_themselves() {
    let d = setup();
    let mut s = open(d.path(), "b", Policy::default());
    let pages = s.ws.pages.len();
    refused(&mut s, "import_markdown", json!({"path": d.path()}));
    refused(&mut s, "import_markdown", json!({"path": d.path().join("notes")}));
    assert_eq!(s.ws.pages.len(), pages);
}

#[test]
fn a_relation_does_not_lead_out_of_the_scope() {
    let d = setup();
    {
        let mut s = open(d.path(), "b", scoped());
        refused(
            &mut s,
            "add_property",
            json!({"database": "Mine", "name": "L", "type": "relation", "relation_database": "Pay"}),
        );
    }
    let mut s = open(d.path(), "c", everything());
    ok(
        &mut s,
        "add_property",
        json!({"database": "Mine", "name": "L", "type": "relation", "relation_database": "Pay"}),
    );
    drop(s);
    let mut s = open(d.path(), "d", scoped());
    refused(&mut s, "update_row", json!({"database": "Mine", "row": "Task", "properties": {"L": ["One"]}}));
    refused(
        &mut s,
        "add_property",
        json!({"database": "Mine", "name": "R", "type": "rollup", "rollup_relation": "L", "rollup_property": "Sum", "rollup_function": "sum"}),
    );
}

#[test]
fn backlinks_and_the_trash_show_only_what_is_in_scope() {
    let d = setup();
    {
        let mut s = open(d.path(), "b", everything());
        ok(&mut s, "create_page", json!({"title": "Twin", "markdown": "outside"}));
        ok(&mut s, "trash_page", json!({"page": "Twin"}));
        ok(&mut s, "create_page", json!({"title": "Twin", "parent": "Public"}));
    }
    let mut s = open(d.path(), "c", scoped());
    assert!(!ok(&mut s, "get_page", json!({"page": "Public"})).contains("Private"));
    refused(&mut s, "restore_page", json!({"page": "Twin"}));
}

#[test]
fn a_ticked_line_leaves_a_locked_card_alone() {
    let d = setup();
    let mut s = open(d.path(), "b", everything());
    let db = s.ws.dbs.iter().find(|(_, x)| x.schema.title == "Mine").unwrap().0.clone();
    let rid = s.ws.dbs[&db].rows.keys().next().unwrap().clone();
    let line = format!("- [ ] do [→ Mine](notecraft://card/{db}/{rid})");
    ok(&mut s, "create_page", json!({"title": "Notes", "markdown": line}));
    ok(&mut s, "lock_page", json!({"page": rid}));
    ok(&mut s, "update_block", json!({"page": "Notes", "index": 0, "checked": true}));
    assert!(ok(&mut s, "query_rows", json!({"database": "Mine"})).contains("Not started"));
}

#[test]
fn pages_naming_each_other_as_parent_end_the_walk() {
    let d = setup();
    let pages = d.path().join("notes/pages");
    for (id, parent) in [("aaaaaaaaaaaa", "bbbbbbbbbbbb"), ("bbbbbbbbbbbb", "aaaaaaaaaaaa")] {
        let text = format!("---\nid: {id}\ntitle: loop {id}\nparent: {parent}\n---\nx\n");
        std::fs::write(pages.join(format!("{id}.md")), text).unwrap();
    }
    let mut s = open(d.path(), "b", Policy { scope: vec!["aaaaaaaaaaaa".into()], ..Policy::default() });
    ok(&mut s, "list_pages", json!({}));
    drop(s);
    let out = tempfile::tempdir().unwrap();
    let mut s = open(d.path(), "c", Policy::default());
    ok(&mut s, "export_markdown", json!({"page": "aaaaaaaaaaaa", "destination": out.path()}));
}
