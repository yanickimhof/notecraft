//! A board from a "Board (JSON)" export: top-level `name`, `lists`, `cards`, `checklists` and
//! `labels`. Lists become the lists of a board, cards keep their labels, dates, checklists and
//! archived state, comments are kept as text. The file is untrusted: its size and counts are
//! bounded, no path or link in it is followed, and what is left out is reported.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::io::Read;
use std::path::Path;

use serde_json::Value;

use crate::blocks::{self, Block, BlockKind};
use crate::database::{PropKind, PropValue, Property, Row, SelectOption, StatusGroup, View, ViewKind};
use crate::import_export::ImportReport;
use crate::kanban::fold;
use crate::workspace::Workspace;
use crate::{Error, Result};

const MAX_BYTES: u64 = 64 * 1024 * 1024;
const MAX_CARDS: usize = 20_000;
const MAX_LISTS: usize = 200;
const MAX_LABELS: usize = 200;
const MAX_ITEMS: usize = 2_000;
const MAX_COMMENTS: usize = 500;
const MAX_NAME: usize = 500;
const MAX_TEXT: usize = 100_000;

/// Names under which a list holds the completed cards.
const DONE: [&str; 8] = ["done", "completed", "complete", "finished", "termine", "terminee", "termines", "fait"];

fn array<'a>(v: &'a Value, key: &str) -> &'a [Value] {
    v.get(key).and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or("")
}

fn flag(v: &Value, key: &str) -> bool {
    v.get(key).and_then(Value::as_bool).unwrap_or(false)
}

fn position(v: &Value) -> f64 {
    v.get("pos").and_then(Value::as_f64).unwrap_or(f64::MAX)
}

/// Words from the file on one line: bounded, without controls or addresses that act in the app.
fn one_line(raw: &str) -> String {
    let short: String = raw.chars().take(MAX_NAME).collect();
    let plain = short.replace(|c: char| c.is_control(), " ").replace("notecraft://", "");
    plain.trim().to_string()
}

/// A Markdown text of the file as blocks, none of which points at a file.
fn body(raw: &str) -> Vec<Block> {
    let short: String = raw.chars().take(MAX_TEXT).filter(|c| !c.is_control() || matches!(c, '\n' | '\t')).collect();
    let mut found = blocks::from_markdown(&short.replace("notecraft://", ""));
    for b in &mut found {
        match &b.kind {
            BlockKind::Image { path } | BlockKind::File { path } => {
                let web = path.starts_with("https://") || path.starts_with("http://");
                let shown = if web { format!("{} {path}", b.text) } else { b.text.clone() };
                b.kind = BlockKind::Paragraph;
                b.text = shown.trim().to_string();
            }
            BlockKind::Database | BlockKind::Meeting => b.kind = BlockKind::Paragraph,
            _ => {}
        }
    }
    found
}

/// A date of the file as the application writes it: a moment in the local time of this computer.
fn date(raw: &str) -> Option<String> {
    if let Ok(moment) = raw.parse::<jiff::Timestamp>() {
        let local = moment.to_zoned_datetime(jiff::tz::TimeZone::system());
        return (1..=9999).contains(&local.year()).then(|| local.strftime("%Y-%m-%dT%H:%M").to_string());
    }
    crate::kanban::date_value(raw).filter(|d| !d.is_empty())
}

/// `name`, numbered until no other option has it.
fn free(options: &[SelectOption], name: &str) -> String {
    let taken = |n: &str| options.iter().any(|o| o.name.eq_ignore_ascii_case(n));
    let mut out = name.to_string();
    let mut k = 2;
    while taken(&out) {
        out = format!("{name} {k}");
        k += 1;
    }
    out
}

fn option(options: &mut Vec<SelectOption>, name: &str, color: &str, group: Option<StatusGroup>) -> String {
    let name = free(options, name);
    options.push(SelectOption { name: name.clone(), color: color.into(), group });
    name
}

/// The lists as the choices of a status field, and the choice each list id became.
fn lists(file: &Value) -> (Vec<SelectOption>, HashMap<&str, String>) {
    let mut open: Vec<&Value> = array(file, "lists").iter().filter(|l| !flag(l, "closed")).take(MAX_LISTS).collect();
    open.sort_by(|a, b| position(a).total_cmp(&position(b)));
    let is_done = |l: &Value| DONE.contains(&fold(text(l, "name").trim()).as_str());
    let (mut options, mut ids) = (Vec::new(), HashMap::new());
    if open.iter().all(|l| is_done(l)) {
        option(&mut options, "To do", "gray", Some(StatusGroup::ToDo));
    }
    for l in &open {
        let group = if is_done(l) {
            StatusGroup::Complete
        } else if options.iter().any(|o: &SelectOption| o.group == Some(StatusGroup::ToDo)) {
            StatusGroup::InProgress
        } else {
            StatusGroup::ToDo
        };
        let color = match group {
            StatusGroup::ToDo => "gray",
            StatusGroup::InProgress => "blue",
            StatusGroup::Complete => "green",
        };
        let name = one_line(text(l, "name"));
        let name = option(&mut options, if name.is_empty() { "List" } else { &name }, color, Some(group));
        ids.insert(text(l, "id"), name);
    }
    // a board needs a place for completed cards
    if !options.iter().any(|o| o.group == Some(StatusGroup::Complete)) {
        option(&mut options, "Done", "green", Some(StatusGroup::Complete));
    }
    (options, ids)
}

fn color_of(raw: &str) -> &'static str {
    match raw.split('_').next().unwrap_or("") {
        "green" | "lime" => "green",
        "yellow" => "yellow",
        "orange" => "orange",
        "red" => "red",
        "purple" => "purple",
        "blue" | "sky" => "blue",
        "pink" => "pink",
        "black" => "gray",
        _ => "default",
    }
}

/// The names of the labels of a card, added to the choices the first time.
fn labels_of<'a>(
    card: &'a Value,
    known: &HashMap<&str, &'a Value>,
    options: &mut Vec<SelectOption>,
    made: &mut BTreeMap<String, String>,
) -> Vec<String> {
    let ids = array(card, "idLabels").iter().filter_map(Value::as_str).filter_map(|id| known.get(id).copied());
    let mut out: Vec<String> = Vec::new();
    for label in ids.chain(array(card, "labels").iter()) {
        let color = text(label, "color");
        let mut name = one_line(text(label, "name"));
        if name.is_empty() {
            name = one_line(color);
        }
        if name.is_empty() {
            continue;
        }
        let key = format!("{name}\n{color}");
        let chosen = match made.get(&key) {
            Some(n) => n.clone(),
            None if options.len() < MAX_LABELS => {
                let n = option(options, &name, color_of(color), None);
                made.insert(key, n.clone());
                n
            }
            None => continue,
        };
        if !out.contains(&chosen) {
            out.push(chosen);
        }
    }
    out
}

fn read(path: &Path) -> Result<Value> {
    let mut bytes = Vec::new();
    fs::File::open(path)?.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(Error::Invalid(format!("the file is larger than {} MiB", MAX_BYTES >> 20)));
    }
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes);
    let file: Value = serde_json::from_slice(bytes).map_err(|e| Error::Invalid(format!("not a JSON file: {e}")))?;
    if !["lists", "cards"].iter().all(|k| file.get(k).is_some_and(Value::is_array)) {
        return Err(Error::Invalid("not a board export: \"lists\" and \"cards\" are expected".into()));
    }
    Ok(file)
}

/// Make a board from the export at `path`. The report's `root_page` is the id of the database.
pub fn import_board(ws: &mut Workspace, path: &Path, parent: Option<&str>) -> Result<ImportReport> {
    let file = read(path)?;
    let mut report = ImportReport::default();
    let mut title = one_line(text(&file, "name"));
    if title.is_empty() {
        title = one_line(&path.file_stem().unwrap_or_default().to_string_lossy());
    }

    let (status_options, list_ids) = lists(&file);
    let all_lists: HashMap<&str, &Value> = array(&file, "lists").iter().map(|l| (text(l, "id"), l)).collect();
    if array(&file, "lists").iter().filter(|l| !flag(l, "closed")).count() > MAX_LISTS {
        report.skipped.push(format!("lists past the first {MAX_LISTS}"));
    }
    let known_labels: HashMap<&str, &Value> = array(&file, "labels").iter().map(|l| (text(l, "id"), l)).collect();

    let mut checklists: HashMap<&str, Vec<&Value>> = HashMap::new();
    for c in array(&file, "checklists") {
        checklists.entry(text(c, "idCard")).or_default().push(c);
    }
    let mut comments: HashMap<&str, Vec<&Value>> = HashMap::new();
    for a in array(&file, "actions").iter().filter(|a| text(a, "type") == "commentCard") {
        if let Some(id) = a.pointer("/data/card/id").and_then(Value::as_str) {
            comments.entry(id).or_default().push(a);
        }
    }

    let mut cards: Vec<&Value> = array(&file, "cards").iter().filter(|c| c.is_object()).collect();
    let unreadable = array(&file, "cards").len() - cards.len();
    if unreadable > 0 {
        report.skipped.push(format!("{unreadable} unreadable card(s)"));
    }
    if cards.len() > MAX_CARDS {
        report.skipped.push(format!("{} cards past the first {MAX_CARDS}", cards.len() - MAX_CARDS));
        cards.truncate(MAX_CARDS);
    }
    let list_position = |c: &Value| all_lists.get(text(c, "idList")).map_or(f64::MAX, |l| position(l));
    cards.sort_by(|a, b| list_position(a).total_cmp(&list_position(b)).then(position(a).total_cmp(&position(b))));

    let db = ws.create_database(parent, &title)?;
    let missing = || Error::NotFound(db.clone());
    let mut schema = ws.dbs.get(&db).ok_or_else(missing)?.schema.clone();
    let mut status = match schema.properties.iter().find(|p| p.kind == PropKind::Status) {
        Some(p) => p.clone(),
        None => Property::new("Status", PropKind::Status),
    };
    status.options = status_options;
    let mut labels = Property::new("Labels", PropKind::MultiSelect);
    let due = Property::new("Due date", PropKind::Date);
    let start = Property::new("Start date", PropKind::Date);

    let first_of = |g| status.options.iter().find(|o| o.group == Some(g)).map(|o| o.name.clone()).unwrap_or_default();
    let (todo, done) = (first_of(StatusGroup::ToDo), first_of(StatusGroup::Complete));
    let completed: HashSet<&String> =
        status.options.iter().filter(|o| o.group == Some(StatusGroup::Complete)).map(|o| &o.name).collect();

    let mut made_labels = BTreeMap::new();
    let mut rows: Vec<Row> = Vec::new();
    let (mut members, mut fields, mut has_start) = (0usize, 0usize, false);
    for card in &cards {
        let id = text(card, "id");
        let mut name = one_line(text(card, "name"));
        if name.is_empty() {
            name = "Untitled".into();
        }
        let mut row = Row::new(&name);
        let list = all_lists.get(text(card, "idList")).map(|l| (one_line(text(l, "name")), flag(l, "closed")));
        let mut chosen = list_ids.get(text(card, "idList")).cloned();
        // the list the card was in, when it cannot stay there
        let mut was = None;
        if flag(card, "dueComplete") && !chosen.as_ref().is_some_and(|c| completed.contains(c)) {
            was = list.as_ref().map(|(n, _)| n.clone());
            chosen = Some(done.clone());
        }
        let chosen = chosen.unwrap_or_else(|| {
            was = list.as_ref().map(|(n, _)| n.clone());
            todo.clone()
        });
        row.set_value(&status, PropValue::Select(chosen));
        row.meta.archived = flag(card, "closed") || list.as_ref().is_some_and(|(_, closed)| *closed);

        let names = labels_of(card, &known_labels, &mut labels.options, &mut made_labels);
        if !names.is_empty() {
            row.set_value(&labels, PropValue::Multi(names));
        }
        for (key, field) in [("due", &due), ("start", &start)] {
            let raw = text(card, key);
            if raw.is_empty() {
                continue;
            }
            match date(raw) {
                Some(d) => {
                    has_start |= key == "start";
                    row.set_value(field, PropValue::Date(d));
                }
                None => report.skipped.push(format!("{name}: a date that could not be read")),
            }
        }

        let mut content = Vec::new();
        if let Some(was) = was.filter(|w| !w.is_empty()) {
            content.push(Block::new(BlockKind::Paragraph, format!("List: {was}")));
        }
        content.extend(body(text(card, "desc")));
        let mut own = checklists.get(id).cloned().unwrap_or_default();
        own.sort_by(|a, b| position(a).total_cmp(&position(b)));
        let mut room = MAX_ITEMS;
        for list in own.iter().take(MAX_LISTS) {
            let heading = one_line(text(list, "name"));
            if !heading.is_empty() {
                content.push(Block::new(BlockKind::Heading(3), heading));
            }
            let mut items: Vec<&Value> = array(list, "checkItems").iter().collect();
            items.sort_by(|a, b| position(a).total_cmp(&position(b)));
            if items.len() > room {
                report.skipped.push(format!("{name}: checklist items past the first {MAX_ITEMS}"));
                items.truncate(room);
            }
            room -= items.len();
            for item in items {
                let checked = text(item, "state") == "complete";
                content.push(Block::new(BlockKind::Todo { checked }, one_line(text(item, "name"))));
            }
        }
        if let Some(said) = comments.get(id) {
            content.push(Block::new(BlockKind::Heading(3), "Comments"));
            let mut said = said.clone();
            said.sort_by_key(|a| text(a, "date"));
            if said.len() > MAX_COMMENTS {
                report.skipped.push(format!("{name}: comments past the first {MAX_COMMENTS}"));
            }
            for a in said.iter().take(MAX_COMMENTS) {
                let who = a.pointer("/memberCreator/fullName").and_then(Value::as_str).unwrap_or("");
                let when = text(a, "date").get(..10).unwrap_or("");
                let head = one_line(&format!("{when} {who}"));
                if !head.is_empty() {
                    content.push(Block::new(BlockKind::Paragraph, head));
                }
                let words = a.pointer("/data/text").and_then(Value::as_str).unwrap_or("");
                content.extend(body(words).into_iter().map(|b| Block { kind: BlockKind::Quote, ..b }));
            }
        }
        row.blocks = content;

        let attached = array(card, "attachments");
        if !attached.is_empty() {
            report.skipped.push(format!("{name}: {} attachment(s)", attached.len()));
        }
        members += usize::from(!array(card, "idMembers").is_empty());
        fields += usize::from(!array(card, "customFieldItems").is_empty());
        rows.push(row);
    }
    if members > 0 {
        report.skipped.push(format!("members of {members} card(s)"));
    }
    if fields > 0 {
        report.skipped.push(format!("custom fields of {fields} card(s)"));
    }

    schema.properties.retain(|p| p.kind == PropKind::Title);
    schema.properties.push(status.clone());
    if !labels.options.is_empty() {
        schema.properties.push(labels);
    }
    schema.properties.push(due);
    if has_start {
        schema.properties.push(start);
    }
    let mut board = View::new("Board", ViewKind::Board);
    board.group_by = Some(status.id.clone());
    board.columns = status.options.iter().map(|o| o.name.clone()).collect();
    board.order = rows.iter().map(|r| r.meta.id.clone()).collect();
    // the other views of a new database name fields that are gone
    for v in &mut schema.views {
        v.visible.clear();
        v.group_by = None;
    }
    schema.views.insert(0, board);

    let ids: Vec<String> = rows.iter().map(|r| r.meta.id.clone()).collect();
    {
        let d = ws.dbs.get_mut(&db).ok_or_else(missing)?;
        d.schema = schema;
        d.rows.extend(rows.into_iter().map(|r| (r.meta.id.clone(), r)));
    }
    ws.save_schema(&db)?;
    for id in &ids {
        ws.save_row(&db, id)?;
    }
    report.databases = 1;
    report.rows = ids.len();
    report.root_page = Some(db);
    for line in &mut report.skipped {
        *line = line.replace(['[', ']', '<', '>'], " ");
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn import(file: &Value) -> (tempfile::TempDir, Workspace, ImportReport) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("board.json");
        fs::write(&path, serde_json::to_vec(file).unwrap()).unwrap();
        let mut ws = Workspace::open(dir.path().join("w")).unwrap();
        let report = import_board(&mut ws, &path, None).unwrap();
        // what is on disk reads back
        let ws = Workspace::open(dir.path().join("w")).unwrap();
        (dir, ws, report)
    }

    #[test]
    fn a_board_keeps_its_lists_labels_dates_checklists_and_archive() {
        let file = json!({
            "name": "Garden",
            "lists": [
                {"id": "b", "name": "Doing", "pos": 2},
                {"id": "a", "name": "Ideas", "pos": 1},
                {"id": "z", "name": "Old", "closed": true, "pos": 3},
            ],
            "labels": [{"id": "l", "name": "Outside", "color": "green_dark"}],
            "cards": [
                {"id": "1", "idList": "a", "name": "Plant", "pos": 1, "desc": "Near the **wall**",
                 "due": "2027-03-01T12:00:00.000Z", "idLabels": ["l"],
                 "attachments": [{"name": "photo.jpg"}], "idMembers": ["m"]},
                {"id": "2", "idList": "b", "name": "Water", "dueComplete": true},
                {"id": "3", "idList": "z", "name": "Rake"},
            ],
            "checklists": [{"idCard": "1", "name": "Buy", "checkItems": [
                {"name": "Soil", "state": "incomplete", "pos": 2},
                {"name": "Seeds", "state": "complete", "pos": 1},
            ]}],
            "actions": [{"type": "commentCard", "date": "2027-01-01T08:00:00Z",
                "memberCreator": {"fullName": "Anna"}, "data": {"text": "Soon", "card": {"id": "1"}}}],
        });
        let (_dir, ws, report) = import(&file);
        let d = &ws.dbs[report.root_page.as_ref().unwrap()];
        assert_eq!((d.schema.title.as_str(), report.rows), ("Garden", 3));
        let field = |name: &str| d.schema.prop_by_name(name).unwrap();
        let lists: Vec<&str> = field("Status").options.iter().map(|o| o.name.as_str()).collect();
        assert_eq!(lists, ["Ideas", "Doing", "Done"]);
        let card = |title: &str| d.rows.values().find(|r| r.meta.title == title).unwrap();
        let plant = card("Plant");
        assert_eq!(plant.value(field("Status")).display(), "Ideas");
        assert_eq!(plant.value(field("Labels")).display(), "Outside");
        assert!(plant.value(field("Due date")).display().starts_with("2027-03-0"));
        let text: Vec<&str> = plant.blocks.iter().map(|b| b.text.as_str()).collect();
        assert_eq!(text, ["Near the **wall**", "Buy", "Seeds", "Soil", "Comments", "2027-01-01 Anna", "Soon"]);
        assert_eq!(plant.blocks[2].kind, BlockKind::Todo { checked: true });
        assert_eq!(card("Water").value(field("Status")).display(), "Done");
        assert_eq!(card("Water").blocks[0].text, "List: Doing");
        assert!(card("Rake").meta.archived && !plant.meta.archived);
        assert_eq!(report.skipped, ["Plant: 1 attachment(s)", "members of 1 card(s)"]);
    }

    #[test]
    fn hostile_files_are_bounded_and_follow_nothing() {
        let long = "x".repeat(MAX_NAME + 100);
        let file = json!({
            "name": "../../outside",
            "lists": [{"id": "a", "name": "Done"}, {"id": "b", "name": "done"}, {"id": "c", "name": ""}, 7],
            "cards": [
                {"id": "1", "idList": "nowhere", "name": long,
                 "desc": "![a](../../../etc/passwd)\n\n- [x] t [→ B](notecraft://card/db/row)\n\n<!--database:Secret-->",
                 "due": "not a date", "labels": [{"name": null, "color": null}]},
                "junk", null,
                {"name": "a\nb", "pos": "first", "idLabels": 5},
            ],
            "checklists": "no",
        });
        let (dir, ws, report) = import(&file);
        let d = &ws.dbs[report.root_page.as_ref().unwrap()];
        assert!(d.dir.starts_with(dir.path().join("w")), "the name makes no path");
        assert_eq!(report.rows, 2);
        for r in d.rows.values() {
            assert!(r.meta.title.chars().count() <= MAX_NAME && !r.meta.title.contains('\n'));
            for b in &r.blocks {
                assert!(!matches!(b.kind, BlockKind::Image { .. } | BlockKind::File { .. } | BlockKind::Database));
                assert!(!b.text.contains("notecraft://"));
            }
        }
        assert!(report.skipped.iter().any(|s| s.starts_with("2 unreadable")), "{:?}", report.skipped);
    }

    #[test]
    fn files_that_are_not_boards_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let mut ws = Workspace::open(dir.path().join("w")).unwrap();
        let deep = "[".repeat(100_000);
        for bad in ["", "{", "[1,2]", "{\"name\":\"x\"}", "{\"lists\":{},\"cards\":[]}", deep.as_str()] {
            let path = dir.path().join("x.json");
            fs::write(&path, bad).unwrap();
            assert!(import_board(&mut ws, &path, None).is_err(), "{bad:.40}");
        }
        assert!(ws.dbs.is_empty(), "nothing is made from a refused file");
    }
}
