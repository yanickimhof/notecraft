//! Card management through MCP, one operation at a time.

#![allow(clippy::unwrap_used)]

use notecraft_mcp::{Policy, Server};
use serde_json::{Value, json};

fn server(dir: &std::path::Path) -> Server {
    let policy = Policy { allow_delete: true, ..Policy::default() };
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

fn id_of(answer: &str) -> String {
    let rest = &answer[answer.find("id ").unwrap() + 3..];
    rest.chars().take_while(char::is_ascii_alphanumeric).collect()
}

fn setup() -> (tempfile::TempDir, Server, String) {
    let dir = tempfile::tempdir().unwrap();
    let mut s = server(dir.path());
    let db = id_of(&ok(&mut s, "create_database", json!({"title": "Tasks", "view": "board"})));
    (dir, s, db)
}

fn add(s: &mut Server, title: &str) -> String {
    id_of(&ok(s, "add_row", json!({"database": "Tasks", "title": title})))
}

fn cards(s: &mut Server, database: &str) -> Vec<Value> {
    serde_json::from_str(&ok(s, "query_rows", json!({"database": database}))).unwrap()
}

fn card(s: &mut Server, database: &str, title: &str) -> Value {
    cards(s, database).into_iter().find(|c| c["title"] == title).unwrap()
}

fn lists(s: &mut Server) -> Vec<String> {
    let v: Value = serde_json::from_str(&ok(s, "get_database", json!({"database": "Tasks"}))).unwrap();
    let status = v["properties"].as_array().unwrap().iter().find(|p| p["type"] == "status").unwrap().clone();
    status["options"].as_array().unwrap().iter().map(|o| o["name"].as_str().unwrap().to_string()).collect()
}

/// A page with one box tied to a new card.
fn tied(s: &mut Server, db: &str, title: &str) -> (String, String) {
    let card = add(s, title);
    let line = format!("- [ ] {title} [→ Tasks](notecraft://card/{db}/{card})");
    let page = id_of(&ok(s, "create_page", json!({"title": format!("About {title}"), "markdown": line})));
    (page, card)
}

fn ticked(s: &mut Server, page: &str) -> bool {
    ok(s, "get_page", json!({"page": page})).contains("- [x]")
}

#[test]
fn a_new_card_goes_to_the_first_list_and_dates_are_checked() {
    let (_d, mut s, _) = setup();
    add(&mut s, "Plain");
    assert_eq!(card(&mut s, "Tasks", "Plain")["properties"]["Status"], "Not started");
    for bad in ["next week", "2027-13-40", "2027-02-30", "2027-1-5", "2027-01-05 25:00", "2027-01-05 9:00"] {
        let why = refused(&mut s, "add_row", json!({"database": "Tasks", "title": "Bad", "properties": {"Date": bad}}));
        assert!(why.contains("not a date"), "{bad}: {why}");
    }
    assert_eq!(cards(&mut s, "Tasks").len(), 1, "a refused card is not half created");
    ok(&mut s, "update_row", json!({"database": "Tasks", "row": "Plain", "properties": {"Date": "2027-01-05 14:00"}}));
    assert_eq!(card(&mut s, "Tasks", "Plain")["properties"]["Date"], "2027-01-05T14:00");
    // one refused value leaves the whole card as it was
    refused(
        &mut s,
        "update_row",
        json!({"database": "Tasks", "row": "Plain", "properties": {"Date": "2027-02-01", "Status": "Nowhere"}}),
    );
    assert_eq!(card(&mut s, "Tasks", "Plain")["properties"]["Date"], "2027-01-05T14:00");
    ok(&mut s, "update_row", json!({"database": "Tasks", "row": "Plain", "properties": {"Date": ""}}));
    assert_eq!(card(&mut s, "Tasks", "Plain")["properties"]["Date"], "");
}

#[test]
fn a_card_never_waits_for_itself() {
    let (_d, mut s, _) = setup();
    for t in ["A", "B", "C"] {
        add(&mut s, t);
    }
    ok(
        &mut s,
        "add_property",
        json!({"database": "Tasks", "name": "Depends on", "type": "relation", "relation_database": "Tasks"}),
    );
    let dep = |s: &mut Server, row: &str, on: &str| {
        call(s, "update_row", json!({"database": "Tasks", "row": row, "properties": {"Depends on": [on]}}))
    };
    assert!(dep(&mut s, "A", "A").0);
    assert!(!dep(&mut s, "B", "A").0);
    assert!(!dep(&mut s, "C", "B").0);
    assert!(dep(&mut s, "A", "C").0, "a loop through other cards");
    assert_eq!(card(&mut s, "Tasks", "A")["properties"]["Depends on"], "");
}

#[test]
fn a_completed_card_ticks_its_lines_and_reopening_unticks_them() {
    let (_d, mut s, db) = setup();
    let (page, card_id) = tied(&mut s, &db, "Call");
    let set = |s: &mut Server, status: &str| {
        ok(s, "update_row", json!({"database": "Tasks", "row": card_id, "properties": {"Status": status}}));
    };
    set(&mut s, "Done");
    assert!(ticked(&mut s, &page));
    set(&mut s, "In progress");
    assert!(!ticked(&mut s, &page));
    // and from the line to the card, whatever the tool
    ok(&mut s, "replace_text", json!({"page": page, "old": "- [ ] Call", "new": "- [x] Call"}));
    assert_eq!(card(&mut s, "Tasks", "Call")["properties"]["Status"], "Done");
}

#[test]
fn reminders_repetition_progress_and_archive() {
    let (_d, mut s, _) = setup();
    add(&mut s, "Water");
    let up = |s: &mut Server, args: Value| {
        let mut a = json!({"database": "Tasks", "row": "Water"});
        a.as_object_mut().unwrap().extend(args.as_object().unwrap().clone());
        call(s, "update_row", a)
    };
    assert!(!up(&mut s, json!({"reminder": "2027-03-01", "repeat": "weekly", "progress": 40})).0);
    let c = card(&mut s, "Tasks", "Water");
    assert_eq!(
        (&c["reminder"], &c["repeat"], &c["progress"]),
        (&json!("2027-03-01 09:00"), &json!("weekly"), &json!(40))
    );
    assert!(ok(&mut s, "get_page", json!({"page": "Water"})).contains("repeat: weekly"));
    assert!(ok(&mut s, "list_reminders", json!({})).contains("Water"));
    for bad in
        [json!({"reminder": "soon"}), json!({"repeat": "yearly"}), json!({"progress": 120}), json!({"archived": "yes"})]
    {
        assert!(up(&mut s, bad.clone()).0, "{bad}");
    }
    assert!(!up(&mut s, json!({"archived": true})).0);
    assert_eq!(card(&mut s, "Tasks", "Water")["archived"], true);
    assert!(!ok(&mut s, "list_reminders", json!({})).contains("Water"), "a card put away reminds of nothing");
    assert!(!up(&mut s, json!({"archived": false, "reminder": "", "repeat": ""})).0);
    let c = card(&mut s, "Tasks", "Water");
    assert!(c.get("reminder").is_none() && c.get("repeat").is_none() && c.get("archived").is_none(), "{c}");
    ok(&mut s, "set_reminder", json!({"page": "Water", "when": "2027-03-02 08:00"}));
    assert_eq!(card(&mut s, "Tasks", "Water")["reminder"], "2027-03-02 08:00");
    // a checklist speaks for itself
    ok(&mut s, "update_row", json!({"database": "Tasks", "row": "Water", "markdown": "- [x] fill\n- [ ] pour"}));
    let c = card(&mut s, "Tasks", "Water");
    assert_eq!((&c["checklist"], &c["progress"]), (&json!("1/2"), &json!(50)));
    assert!(up(&mut s, json!({"progress": 10})).0);
}

#[test]
fn a_repeating_card_completed_by_an_assistant_comes_back() {
    let (_d, mut s, _) = setup();
    ok(
        &mut s,
        "add_row",
        json!({"database": "Tasks", "title": "Rent", "repeat": "monthly", "properties": {"Date": "2099-01-31"}}),
    );
    ok(&mut s, "update_row", json!({"database": "Tasks", "row": "Rent", "properties": {"Status": "Done"}}));
    let all = cards(&mut s, "Tasks");
    assert_eq!(all.len(), 1, "the same card, never a copy: {all:?}");
    let card = &all[0];
    assert_eq!(card["properties"]["Status"], "Not started");
    assert_eq!((&card["properties"]["Date"], &card["repeat"]), (&json!("2099-02-28"), &json!("monthly")));
    // completed again, it goes one month further, on the day it aims at
    ok(&mut s, "update_row", json!({"database": "Tasks", "row": "Rent", "properties": {"Status": "Done"}}));
    let all = cards(&mut s, "Tasks");
    assert_eq!(all.len(), 1, "{all:?}");
    assert_eq!(all[0]["properties"]["Date"], "2099-03-31");
}

#[test]
fn lists_are_added_renamed_moved_and_removed() {
    let (dir, mut s, _) = setup();
    add(&mut s, "One");
    ok(&mut s, "add_list", json!({"database": "Tasks", "name": "Blocked", "position": 2}));
    assert_eq!(lists(&mut s), ["Not started", "In progress", "Blocked", "Done"]);
    ok(&mut s, "move_list", json!({"database": "Tasks", "list": "Blocked", "position": 0}));
    assert_eq!(lists(&mut s), ["Blocked", "Not started", "In progress", "Done"]);
    ok(&mut s, "rename_list", json!({"database": "Tasks", "list": "Not started", "new_name": "To do"}));
    assert_eq!(card(&mut s, "Tasks", "One")["properties"]["Status"], "To do");
    refused(&mut s, "add_list", json!({"database": "Tasks", "name": "done"}));
    refused(&mut s, "rename_list", json!({"database": "Tasks", "list": "Done", "new_name": "To do"}));
    refused(&mut s, "delete_list", json!({"database": "Tasks", "list": "To do", "move_to": "Blocked"}));
    refused(&mut s, "delete_list", json!({"database": "Tasks", "list": "Done"}));
    ok(&mut s, "update_row", json!({"database": "Tasks", "row": "One", "properties": {"Status": "Blocked"}}));
    let why = refused(&mut s, "delete_list", json!({"database": "Tasks", "list": "Blocked"}));
    assert!(why.contains("move_to"), "{why}");
    ok(&mut s, "delete_list", json!({"database": "Tasks", "list": "Blocked", "move_to": "In progress"}));
    assert_eq!(lists(&mut s), ["To do", "In progress", "Done"]);
    drop(s);
    let mut s = server(dir.path());
    assert_eq!(lists(&mut s), ["To do", "In progress", "Done"]);
    assert_eq!(card(&mut s, "Tasks", "One")["properties"]["Status"], "In progress");
}

#[test]
fn a_card_is_duplicated_and_moved_to_another_board() {
    let (_d, mut s, db) = setup();
    let (page, card_id) = tied(&mut s, &db, "Trip");
    ok(
        &mut s,
        "update_row",
        json!({"database": "Tasks", "row": card_id, "properties": {"Status": "In progress", "Tags": ["Family"]}, "progress": 30, "repeat": "weekly"}),
    );
    ok(&mut s, "duplicate_page", json!({"page": card_id}));
    let copies: Vec<Value> = cards(&mut s, "Tasks").into_iter().filter(|c| c["title"] == "Trip").collect();
    assert_eq!(copies.len(), 2);
    assert!(copies.iter().all(|c| c["progress"] == 30 && c["properties"]["Tags"] == "Family"), "{copies:?}");
    assert_eq!(copies.iter().filter(|c| c.get("repeat").is_some()).count(), 1, "one of them repeats");

    ok(&mut s, "create_database", json!({"title": "Home", "view": "board"}));
    assert!(refused(&mut s, "move_page", json!({"page": card_id, "parent": "About Trip"})).contains("move_card"));
    ok(&mut s, "move_card", json!({"database": "Tasks", "row": card_id, "to_database": "Home"}));
    let moved = card(&mut s, "Home", "Trip");
    assert_eq!(moved["properties"]["Status"], "In progress");
    assert_eq!((&moved["progress"], &moved["repeat"]), (&json!(30), &json!("weekly")));
    assert_eq!(cards(&mut s, "Tasks").len(), 1);
    // the line follows the card to its new board: it repeats, so completing it opens both again
    ok(&mut s, "update_row", json!({"database": "Home", "row": "Trip", "properties": {"Status": "Done"}}));
    assert_eq!(card(&mut s, "Home", "Trip")["properties"]["Status"], "Not started");
    assert!(!ticked(&mut s, &page));
    // once it no longer repeats, it stays completed and its line is ticked
    ok(
        &mut s,
        "update_row",
        json!({"database": "Home", "row": "Trip", "repeat": "", "properties": {"Status": "Done"}}),
    );
    assert!(ticked(&mut s, &page));
}

#[test]
fn locked_cards_and_boards_refuse_every_new_operation() {
    let (_d, mut s, _) = setup();
    let id = add(&mut s, "Fixed");
    add(&mut s, "Free");
    ok(&mut s, "create_database", json!({"title": "Home", "view": "board"}));
    ok(&mut s, "lock_page", json!({"page": id}));
    refused(&mut s, "lock_page", json!({"page": id, "locked": false}));
    for (tool, args) in [
        ("update_row", json!({"database": "Tasks", "row": "Fixed", "archived": true})),
        ("set_reminder", json!({"page": id, "when": "2027-01-05 09:00"})),
        ("move_card", json!({"database": "Tasks", "row": "Fixed", "to_database": "Home"})),
        ("rename_list", json!({"database": "Tasks", "list": "Not started", "new_name": "Later"})),
    ] {
        refused(&mut s, tool, args);
    }
    assert_eq!(card(&mut s, "Tasks", "Fixed")["properties"]["Status"], "Not started");
    ok(&mut s, "lock_page", json!({"page": "Home"}));
    refused(&mut s, "move_card", json!({"database": "Tasks", "row": "Free", "to_database": "Home"}));
    refused(&mut s, "add_list", json!({"database": "Home", "name": "X"}));
}

#[test]
fn a_confined_assistant_cannot_move_a_card_outside_its_scope_by_ticking_a_line() {
    let (dir, mut s, db) = setup();
    let card_id = add(&mut s, "Private");
    let line = format!("- [ ] look [→ Tasks](notecraft://card/{db}/{card_id})");
    let page = id_of(&ok(&mut s, "create_page", json!({"title": "Shared", "markdown": line})));
    drop(s);
    let policy = Policy { scope: vec!["Shared".into()], ..Policy::default() };
    let mut s = Server::open_at(&dir.path().join("notes"), &dir.path().join("index/index.db"), policy).unwrap();
    ok(&mut s, "update_block", json!({"page": page, "index": 0, "checked": true}));
    drop(s);
    let mut s = server(dir.path());
    assert_eq!(card(&mut s, "Tasks", "Private")["properties"]["Status"], "Not started");
}

#[test]
fn an_assistant_sets_richer_repeats_and_durations() {
    let (_dir, mut s, _) = setup();
    ok(
        &mut s,
        "add_row",
        json!({"database": "Tasks", "title": "Water", "repeat": "2w", "duration": "1h30", "properties": {"Date": "2099-03-02"}}),
    );
    let c = card(&mut s, "Tasks", "Water");
    assert_eq!((&c["repeat"], &c["duration"]), (&json!("2w"), &json!("1 h 30")));
    // what is read back can be written back
    ok(&mut s, "update_row", json!({"database": "Tasks", "row": "Water", "duration": c["duration"]}));
    ok(&mut s, "update_row", json!({"database": "Tasks", "row": "Water", "properties": {"Status": "Done"}}));
    assert_eq!(card(&mut s, "Tasks", "Water")["properties"]["Date"], json!("2099-03-16"));
    ok(&mut s, "update_row", json!({"database": "Tasks", "row": "Water", "repeat": "after:10d"}));
    ok(&mut s, "update_row", json!({"database": "Tasks", "row": "Water", "properties": {"Status": "Done"}}));
    let c = card(&mut s, "Tasks", "Water");
    let due: jiff::civil::Date = c["properties"]["Date"].as_str().unwrap().parse().unwrap();
    let ahead = jiff::ZonedDateTime::now().date().until(due).unwrap().get_days();
    assert!((9..=11).contains(&ahead), "counted from the completion: {due}");
    for bad in [
        json!({"repeat": "0d"}),
        json!({"repeat": "fortnightly"}),
        json!({"duration": "soon"}),
        json!({"duration": "30"}),
    ] {
        let mut args = json!({"database": "Tasks", "row": "Water", "title": "Changed"});
        args.as_object_mut().unwrap().extend(bad.as_object().unwrap().clone());
        refused(&mut s, "update_row", args);
    }
    let c = card(&mut s, "Tasks", "Water");
    assert_eq!((&c["repeat"], &c["duration"], &c["title"]), (&json!("after:10d"), &json!("1 h 30"), &json!("Water")));
    ok(&mut s, "update_row", json!({"database": "Tasks", "row": "Water", "repeat": "", "duration": ""}));
    let c = card(&mut s, "Tasks", "Water");
    assert!(c.get("repeat").is_none() && c.get("duration").is_none(), "{c}");
}

#[test]
fn locked_and_out_of_scope_cards_keep_their_repeat_and_duration() {
    let (dir, mut s, _) = setup();
    ok(&mut s, "add_row", json!({"database": "Tasks", "title": "Fixed", "duration": "30m"}));
    let id = card(&mut s, "Tasks", "Fixed")["id"].as_str().unwrap().to_string();
    ok(&mut s, "lock_page", json!({"page": id}));
    for change in [json!({"duration": "2h"}), json!({"repeat": "weekdays"})] {
        let mut args = json!({"database": "Tasks", "row": "Fixed"});
        args.as_object_mut().unwrap().extend(change.as_object().unwrap().clone());
        refused(&mut s, "update_row", args);
    }
    ok(&mut s, "create_page", json!({"title": "Shared"}));
    drop(s);
    let policy = Policy { scope: vec!["Shared".into()], ..Policy::default() };
    let mut s = Server::open_at(&dir.path().join("notes"), &dir.path().join("index/index.db"), policy).unwrap();
    refused(&mut s, "update_row", json!({"database": "Tasks", "row": id, "duration": "2h"}));
}
