//! A hostile or confused MCP client: junk arguments, every tool aimed at a page outside the
//! scope, and file paths that try to reach secrets through links. Nothing may panic, leak the
//! protected page, or touch a file outside the allowed folders.
#![allow(clippy::unwrap_used)]

use notecraft_mcp::{Policy, Server};
use serde_json::{json, Value};
use std::panic::{catch_unwind, AssertUnwindSafe};

const SECRET: &str = "ZEBRA-SECRET-4711";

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

fn tool_names(s: &mut Server) -> Vec<String> {
    let r = s.handle(json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"})).unwrap();
    r["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap().to_string()).collect()
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

fn junk(r: &mut Rng, depth: u8) -> Value {
    match r.next() % 9 {
        0 => Value::Null,
        1 => json!(r.next() as i64),
        2 => json!(-1.5e300),
        3 => json!(r.next().is_multiple_of(2)),
        4 => json!("x".repeat((r.next() % 5000) as usize)),
        5 => json!("../../../etc/passwd\u{0}\n\u{202e}"),
        6 if depth < 6 => Value::Array((0..(r.next() % 4)).map(|_| junk(r, depth + 1)).collect()),
        7 if depth < 6 => {
            let mut m = serde_json::Map::new();
            for k in ["page", "id", "text", "type", "markdown", "blocks", "parent", "index", "path"] {
                if r.next().is_multiple_of(2) {
                    m.insert(k.into(), junk(r, depth + 1));
                }
            }
            Value::Object(m)
        }
        _ => json!("{{{{[[[[<script>"),
    }
}

#[test]
fn every_tool_survives_junk_arguments() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Server::open_at(
        &dir.path().join("notes"),
        &dir.path().join("index/index.db"),
        Policy { allow_delete: true, ..Policy::default() },
    )
    .unwrap();
    call(&mut s, "create_page", json!({"title": "Seed", "markdown": "# a\n\ntext"}));
    let names = tool_names(&mut s);
    assert!(names.len() > 40);
    let mut r = Rng(0xdeadbeefcafef00d);
    for round in 0..600 {
        for name in &names {
            if name == "empty_trash"
                || name == "export_markdown"
                || name == "import_markdown"
                || name == "add_attachment"
            {
                continue; // file tools are exercised separately below
            }
            let args = match r.next() % 3 {
                0 => junk(&mut r, 0),
                1 => {
                    json!({"page": junk(&mut r, 0), "id": junk(&mut r, 0), "text": junk(&mut r, 0), "markdown": junk(&mut r, 0), "blocks": junk(&mut r, 0)})
                }
                _ => {
                    json!({"page": "Seed", "block": junk(&mut r, 0), "index": junk(&mut r, 0), "type": junk(&mut r, 0), "text": junk(&mut r, 0)})
                }
            };
            let out = catch_unwind(AssertUnwindSafe(|| {
                s.handle(json!({"jsonrpc": "2.0", "id": round, "method": "tools/call", "params": {"name": name, "arguments": args.clone()}}))
            }));
            assert!(out.is_ok(), "{name} panicked on {args}");
        }
    }
    // protocol-level junk
    for line in [
        "",
        "{",
        "[]",
        "null",
        "42",
        "{\"jsonrpc\":\"2.0\"}",
        "{\"method\":5}",
        "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/call\"}",
        "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/call\",\"params\":{\"name\":42}}",
        "[1,2,{\"method\":\"ping\"}]",
    ] {
        let out = catch_unwind(AssertUnwindSafe(|| s.handle_line(line)));
        assert!(out.is_ok(), "protocol junk panicked: {line}");
    }
    let nested = "[".repeat(100_000);
    assert!(catch_unwind(AssertUnwindSafe(|| s.handle_line(&nested))).is_ok());
}

#[test]
fn no_tool_reaches_a_page_outside_the_scope() {
    let dir = tempfile::tempdir().unwrap();
    let notes = dir.path().join("notes");
    let index = dir.path().join("index/index.db");
    {
        let mut open = Server::open_at(&notes, &index, Policy { allow_delete: true, ..Policy::default() }).unwrap();
        assert!(!call(&mut open, "create_page", json!({"title": "Work", "markdown": "inside"})).0);
        assert!(
            !call(&mut open, "create_page", json!({"title": "Vault", "markdown": format!("{SECRET} in the body")})).0
        );
        assert!(
            !call(&mut open, "create_page", json!({"title": "Secret child", "parent": "Vault", "markdown": SECRET})).0
        );
        assert!(
            !call(&mut open, "create_page", json!({"title": "Linker", "parent": "Work", "markdown": "see [[Vault]]"}))
                .0
        );
    }
    let mut s =
        Server::open_at(&notes, &index, Policy { scope: vec!["Work".into()], allow_delete: true, ..Policy::default() })
            .unwrap();
    let names = tool_names(&mut s);
    let target = |t: &str| {
        json!({"page": t, "id": t, "row": t, "database": t, "db": t, "parent": t, "title": t, "name": "n",
               "markdown": "HACK", "text": "HACK", "find": "ZEBRA", "replace": "HACK", "query": SECRET, "cursor": "0",
               "destination": "/tmp/nc-adv-out", "blocks": [{"type": "paragraph", "text": "HACK"}], "block": 0, "index": 0, "limit": 50})
    };
    for t in ["Vault", "Secret child"] {
        for name in &names {
            if matches!(name.as_str(), "add_attachment" | "import_markdown") {
                continue;
            }
            let (err, out) = call(&mut s, name, target(t));
            assert!(!out.contains(SECRET), "{name} leaked the protected body when aimed at {t}: {out}");
            let _ = err;
        }
    }
    // listings and search must not show the protected pages at all
    for (name, args) in [
        ("list_pages", json!({})),
        ("search", json!({"query": "ZEBRA"})),
        ("recent_pages", json!({})),
        ("favorites", json!({})),
    ] {
        let (_, out) = call(&mut s, name, args);
        assert!(!out.contains("Vault") && !out.contains(SECRET), "{name} listed a protected page: {out}");
    }
    drop(s);
    // nothing outside the scope was changed or deleted
    let mut open = Server::open_at(&notes, &index, Policy::default()).unwrap();
    let (err, vault) = call(&mut open, "get_page", json!({"page": "Vault"}));
    assert!(!err && vault.contains(SECRET) && !vault.contains("HACK"), "the protected page was altered: {vault}");
    let (err, child) = call(&mut open, "get_page", json!({"page": "Secret child"}));
    assert!(!err && child.contains(SECRET) && !child.contains("HACK"), "{child}");
}

#[cfg(unix)]
#[test]
fn links_cannot_smuggle_secrets_through_the_file_tools() {
    use std::os::unix::fs::symlink;
    let home = std::env::var("HOME").unwrap();
    let hidden = std::path::Path::new(&home).join(format!(".nc-adv-{}", std::process::id()));
    std::fs::create_dir_all(&hidden).unwrap();
    let secret = hidden.join("token.txt");
    std::fs::write(&secret, "TOP-SECRET-TOKEN").unwrap();
    let dir = tempfile::tempdir().unwrap();
    let link = dir.path().join("innocent.txt");
    symlink(&secret, &link).unwrap();
    let dirlink = dir.path().join("folder");
    symlink(&hidden, &dirlink).unwrap();
    let mut s =
        Server::open_at(&dir.path().join("notes"), &dir.path().join("index/index.db"), Policy::default()).unwrap();
    for p in [link.clone(), dirlink.join("token.txt"), dirlink.clone()] {
        let (err, msg) = call(&mut s, "add_attachment", json!({"path": p.to_string_lossy()}));
        assert!(err, "{p:?} reached a hidden folder through a link: {msg}");
        let (err, _) = call(&mut s, "import_markdown", json!({"path": p.to_string_lossy()}));
        assert!(err, "{p:?} imported through a link");
    }
    // exporting through a link into a hidden folder must be refused too
    let (err, _) = call(&mut s, "export_markdown", json!({"destination": dirlink.join("out").to_string_lossy()}));
    assert!(err, "export wrote through a link into a hidden folder");
    assert!(!hidden.join("out").exists());
    let _ = std::fs::remove_dir_all(&hidden);
}
