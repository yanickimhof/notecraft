//! Files in the synced notes folder may have been put there by someone else: an attachment that
//! is a symbolic link is never served to the assistant.
#![allow(clippy::unwrap_used)]

use notecraft_mcp::{Policy, Server};
use serde_json::json;

#[cfg(unix)]
#[test]
fn an_attachment_that_is_a_link_out_of_the_workspace_is_not_served_to_the_assistant() {
    let dir = tempfile::tempdir().unwrap();
    let notes = dir.path().join("notes");
    let outside = dir.path().join("home/.ssh");
    std::fs::create_dir_all(notes.join("assets")).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("id_rsa"), "PRIVATE-KEY-OUTSIDE-9931").unwrap();
    // a link synced in by someone else, named like any attachment
    std::os::unix::fs::symlink(outside.join("id_rsa"), notes.join("assets/notes.txt")).unwrap();
    let mut s = Server::open_at(&notes, &dir.path().join("index/index.db"), Policy::default()).unwrap();
    let r = s
        .handle(json!({"jsonrpc": "2.0", "id": 1, "method": "resources/read", "params": {"uri": "notecraft://asset/notes.txt"}}))
        .unwrap();
    assert!(
        !r.to_string().contains("PRIVATE-KEY-OUTSIDE-9931"),
        "the assistant read a file outside the workspace: {r}"
    );
}
