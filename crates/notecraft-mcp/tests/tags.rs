//! Page tags through MCP: what a client may read and change, and what it may not.

#![allow(clippy::unwrap_used)]

use notecraft_mcp::{Policy, Server};
use serde_json::{json, Value};

fn server(dir: &std::path::Path, policy: Policy) -> Server {
    Server::open_at(&dir.join("notes"), &dir.join("index/index.db"), policy).unwrap()
}

fn call(s: &mut Server, name: &str, args: Value) -> (bool, String) {
    let r = s
        .handle(json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": name, "arguments": args}}))
        .unwrap();
    let res = &r["result"];
    (res["isError"].as_bool().unwrap(), res["content"][0]["text"].as_str().unwrap().to_string())
}

fn ok(s: &mut Server, name: &str, args: Value) -> String {
    let (err, text) = call(s, name, args);
    assert!(!err, "{name}: {text}");
    text
}

fn refused(s: &mut Server, name: &str, args: Value) -> String {
    let (err, text) = call(s, name, args);
    assert!(err, "{name} should be refused: {text}");
    text
}

#[test]
fn tags_are_written_read_searched_and_kept_on_disk() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = server(dir.path(), Policy::default());
    ok(&mut s, "create_page", json!({"title": "Verbier", "markdown": "snow"}));
    ok(&mut s, "create_page", json!({"title": "Zermatt"}));
    assert_eq!(ok(&mut s, "list_tags", json!({})), "No tags.");

    ok(&mut s, "set_tags", json!({"page": "Verbier", "tags": ["#Ski", " Family trip ", "ski"]}));
    ok(&mut s, "set_tags", json!({"page": "Zermatt", "add": ["ski", "été"]}));
    assert_eq!(ok(&mut s, "list_tags", json!({})), "- ski (2)\n- family-trip (1)\n- été (1)");
    assert!(ok(&mut s, "get_page", json!({"page": "Verbier"})).contains("tags: ski, family-trip"));

    let both = ok(&mut s, "find_by_tags", json!({"tags": ["SKI", "#family trip"]}));
    assert!(both.contains("Verbier") && !both.contains("Zermatt"), "{both}");
    assert!(ok(&mut s, "find_by_tags", json!({"tags": ["ski"], "limit": 1})).contains("1 more"));

    ok(&mut s, "set_tags", json!({"page": "Zermatt", "remove": ["été", "never-there"]}));
    // the body is untouched and the tags survive a restart
    drop(s);
    let mut s = server(dir.path(), Policy::default());
    assert!(ok(&mut s, "get_page", json!({"page": "Verbier"})).contains("snow"));
    assert_eq!(ok(&mut s, "list_tags", json!({})), "- ski (2)\n- family-trip (1)");
    ok(&mut s, "set_tags", json!({"page": "Verbier", "tags": []}));
    assert_eq!(ok(&mut s, "list_tags", json!({})), "- ski (1)");
}

#[test]
fn a_mistake_never_clears_the_tags() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = server(dir.path(), Policy::default());
    ok(&mut s, "create_page", json!({"title": "Page"}));
    ok(&mut s, "create_database", json!({"title": "Tasks"}));
    ok(&mut s, "add_row", json!({"database": "Tasks", "title": "Row"}));
    ok(&mut s, "set_tags", json!({"page": "Page", "tags": ["keep"]}));
    for args in [
        json!({"page": "Page"}),
        json!({"page": "Page", "tags": "work"}),
        json!({"page": "Page", "tags": [1]}),
        json!({"page": "Page", "tags": ["#"]}),
        json!({"page": "Page", "tags": [], "add": ["x"]}),
        json!({"page": "Nope", "add": ["x"]}),
        json!({"page": "Tasks", "add": ["x"]}),
        json!({"page": "Row", "add": ["x"]}),
    ] {
        refused(&mut s, "set_tags", args);
    }
    refused(&mut s, "find_by_tags", json!({"tags": []}));
    assert_eq!(ok(&mut s, "list_tags", json!({})), "- keep (1)");
}

#[test]
fn a_tag_cannot_break_the_page_header() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = server(dir.path(), Policy::default());
    ok(&mut s, "create_page", json!({"title": "Page", "markdown": "body"}));
    let hostile = ["a\n---\nlocked: true", "x, y", "\"quoted\"", "[list]", "key: value", "true", "123", "🎿", "a'b"];
    ok(&mut s, "set_tags", json!({"page": "Page", "tags": hostile}));
    let before = ok(&mut s, "list_tags", json!({}));
    drop(s);
    let mut s = server(dir.path(), Policy::default());
    assert_eq!(ok(&mut s, "list_tags", json!({})), before);
    let page = ok(&mut s, "get_page", json!({"page": "Page"}));
    assert!(page.contains("body") && !page.contains("locked: yes"), "{page}");
}

#[test]
fn read_only_lock_and_scope_hold_for_tags() {
    let dir = tempfile::tempdir().unwrap();
    {
        let mut s = server(dir.path(), Policy::default());
        ok(&mut s, "create_page", json!({"title": "Open"}));
        ok(&mut s, "create_page", json!({"title": "Inside", "parent": "Open"}));
        ok(&mut s, "create_page", json!({"title": "Secret"}));
        ok(&mut s, "set_tags", json!({"page": "Inside", "tags": ["shared"]}));
        ok(&mut s, "set_tags", json!({"page": "Secret", "tags": ["shared", "hidden"]}));
    }
    {
        let mut s = server(dir.path(), Policy::read_only());
        refused(&mut s, "set_tags", json!({"page": "Inside", "add": ["x"]}));
        assert!(ok(&mut s, "list_tags", json!({})).contains("hidden"));
    }
    {
        let policy = Policy { scope: vec!["Open".into()], ..Policy::default() };
        let mut s = server(dir.path(), policy);
        assert_eq!(ok(&mut s, "list_tags", json!({})), "- shared (1)");
        assert!(!ok(&mut s, "find_by_tags", json!({"tags": ["shared"]})).contains("Secret"));
        assert_eq!(ok(&mut s, "find_by_tags", json!({"tags": ["hidden"]})), "No results.");
        refused(&mut s, "set_tags", json!({"page": "Secret", "add": ["x"]}));
    }
    let mut s = server(dir.path(), Policy::default());
    ok(&mut s, "lock_page", json!({"page": "Open"}));
    refused(&mut s, "set_tags", json!({"page": "Open", "add": ["x"]}));
    refused(&mut s, "set_tags", json!({"page": "Inside", "tags": []}));
    assert!(ok(&mut s, "get_page", json!({"page": "Inside"})).contains("tags: shared"));
}
