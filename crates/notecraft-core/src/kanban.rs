//! What the cards of a board can do beyond holding fields: which field plays which part, repeating
//! cards, dependencies, and moves between boards. Shared by the application and the MCP server.

use crate::blocks::{Block, BlockKind};
use crate::card_time::{Repeat, Unit};
use crate::cards::CARD_URL;
use crate::database::{self, COLORS, PropKind, PropValue, Property, SelectOption, StatusGroup, ViewKind};
use crate::workspace::{DocId, Workspace};

pub const LABELS: [&str; 2] = ["Étiquettes", "Labels"];
pub const DUE: [&str; 3] = ["Échéance", "Due date", "Due"];
pub const START: [&str; 3] = ["Début", "Start date", "Start"];

/// A day, with or without a time, written as the application writes it. `None` when it is not one.
pub fn date_value(text: &str) -> Option<String> {
    let text = text.trim();
    if text.is_empty() {
        return Some(String::new());
    }
    let (day, time) = match text.split_once([' ', 'T']) {
        Some((d, t)) => (d, Some(t)),
        None => (text, None),
    };
    let shaped = |s: &str, shape: &str| {
        s.len() == shape.len()
            && s.chars().zip(shape.chars()).all(|(c, w)| if w == '0' { c.is_ascii_digit() } else { c == w })
    };
    if !shaped(day, "0000-00-00") || day.parse::<jiff::civil::Date>().is_err() {
        return None;
    }
    match time {
        None => Some(day.to_string()),
        Some(t) => (shaped(t, "00:00") && t.parse::<jiff::civil::Time>().is_ok()).then(|| format!("{day}T{t}")),
    }
}

/// The field holding the start of a card.
pub fn is_start(p: &Property) -> bool {
    START.contains(&p.name.as_str())
}

/// The field holding the deadline: one named as such, else the only other date.
pub fn due_prop(schema: &database::Schema) -> Option<&Property> {
    let dates = || schema.properties.iter().filter(|p| p.kind == PropKind::Date && !is_start(p));
    // a "Birthday" or a "Signed on" is a date, not a deadline
    dates()
        .find(|p| DUE.contains(&p.name.as_str()))
        .or_else(|| dates().find(|p| DEADLINES.contains(&p.name.to_lowercase().as_str())))
}

/// Other names under which a date is taken as the deadline.
const DEADLINES: [&str; 12] = [
    "date",
    "deadline",
    "échéance",
    "due",
    "due date",
    "date limite",
    "when",
    "quand",
    "jour",
    "day",
    "planned",
    "prévu",
];

/// The property whose choices are the labels of a card: one named so, else the first multiple choice.
pub fn labels_prop<'a>(schema: &'a database::Schema, skip: &str) -> Option<&'a Property> {
    let named = |p: &&Property| {
        p.id != skip && matches!(p.kind, PropKind::MultiSelect | PropKind::Select) && LABELS.contains(&p.name.as_str())
    };
    let any = || schema.properties.iter().find(|p| p.kind == PropKind::MultiSelect && p.id != skip);
    schema.properties.iter().find(named).or_else(any)
}

pub const PRIORITY: [&str; 2] = ["Priorité", "Priority"];
pub const LEVELS: [[&str; 2]; 3] = [["Haute", "High"], ["Moyenne", "Medium"], ["Basse", "Low"]];

/// The field holding the priority of a board, if it has one.
pub fn priority_prop(schema: &database::Schema) -> Option<&Property> {
    schema.properties.iter().find(|p| p.kind == PropKind::Select && PRIORITY.contains(&p.name.as_str()))
}

/// The level an option stands for by its name, in either language.
pub fn level_named(name: &str) -> Option<u8> {
    let name = fold(name);
    LEVELS.iter().position(|names| names.iter().any(|n| fold(n) == name)).map(|i| i as u8)
}

/// 0 high, 1 medium, 2 low: by the name of the chosen option; by its place in the field when the
/// board has its own words.
pub fn level_of(schema: &database::Schema, row: &database::Row) -> Option<u8> {
    let p = priority_prop(schema)?;
    let chosen = row.value(p).display();
    let at = p.options.iter().position(|o| o.name == chosen)?;
    if p.options.iter().any(|o| level_named(&o.name).is_some()) { level_named(&chosen) } else { Some(at.min(2) as u8) }
}

pub const DEPENDS: [&str; 2] = ["Dépend de", "Depends on"];

/// The relation of a database to itself that holds the dependencies.
pub fn depends_prop<'a>(schema: &'a database::Schema, db: &str) -> Option<&'a Property> {
    schema.properties.iter().find(|p| {
        p.kind == PropKind::Relation
            && p.relation_db.as_deref().is_none_or(|t| t == db)
            && DEPENDS.contains(&p.name.as_str())
    })
}

/// The cards `rid` waits for, leaving out the ones in the trash.
pub fn depends_on(ws: &Workspace, db: &str, rid: &str) -> Vec<String> {
    let d = &ws.dbs[db];
    let Some(p) = depends_prop(&d.schema, db) else { return Vec::new() };
    match d.rows.get(rid).map(|r| r.value(p)) {
        Some(PropValue::Multi(ids)) => {
            ids.into_iter().filter(|id| d.rows.get(id).is_some_and(|r| r.meta.trashed.is_none())).collect()
        }
        _ => Vec::new(),
    }
}

/// Whether `from` waits for `to`, directly or through other cards.
pub fn waits_for(ws: &Workspace, db: &str, from: &str, to: &str) -> bool {
    let (mut seen, mut next) = (std::collections::HashSet::new(), vec![from.to_string()]);
    while let Some(id) = next.pop() {
        for dep in depends_on(ws, db, &id) {
            if dep == to {
                return true;
            }
            if seen.insert(dep.clone()) {
                next.push(dep);
            }
        }
    }
    false
}

/// The day of the month a monthly rhythm aims at, starting from `day`: the remembered one when `day`
/// is the last of a shorter month, otherwise the day itself (the person may have moved it).
pub fn anchor(day: jiff::civil::Date, stored: u8) -> u8 {
    let own = day.day().unsigned_abs();
    if day.day() == day.days_in_month() && stored > own { stored } else { own }
}

/// The first step after `from` that is not already past.
pub fn next_day(
    from: jiff::civil::Date,
    repeat: &str,
    wanted: u8,
    today: jiff::civil::Date,
) -> Option<jiff::civil::Date> {
    let rule = Repeat::parse(repeat)?;
    let mut day = rule.step(from, wanted)?;
    while day < today {
        day = rule.step(day, wanted)?;
    }
    Some(day)
}

/// A reminder moved to its next occurrence, keeping the time of day, with the day of the month to
/// remember. One counted from completion rings again at the same pace until the card is completed.
pub fn next_reminder(when: &str, repeat: &str, stored: u8, today: jiff::civil::Date) -> Option<(String, u8)> {
    let rule = Repeat::parse(repeat)?;
    let date: jiff::civil::Date = when.get(..10)?.parse().ok()?;
    let wanted = anchor(date, stored);
    let mut day = rule.step(date, wanted)?;
    while day <= today {
        day = rule.step(day, wanted)?;
    }
    Some((format!("{day}{}", when.get(10..)?), if rule.unit == Unit::Month { wanted } else { 0 }))
}

/// The local day of the last change of a card: the day it was completed, right after that.
pub fn changed_day(row: &database::Row) -> jiff::civil::Date {
    let stamp: Option<jiff::Timestamp> = row.meta.updated.parse().ok();
    stamp
        .map_or_else(|| jiff::ZonedDateTime::now().date(), |t| t.to_zoned_datetime(jiff::tz::TimeZone::system()).date())
}

/// A reminder moved by the days that separate `was` from `day`.
fn shifted(when: &str, was: jiff::civil::Date, day: jiff::civil::Date) -> Option<String> {
    let date: jiff::civil::Date = when.get(..10)?.parse().ok()?;
    let gap = was.until(day).ok()?.get_days();
    let moved = date.checked_add(jiff::Span::new().days(gap)).ok()?;
    Some(format!("{moved}{}", when.get(10..)?))
}

/// A completed card that repeats is the same card again: back in the first open list, dated for the
/// next time, its boxes empty. No copy stays among the completed ones. The rules of the board, if it
/// has any, are applied after that.
pub fn renew(ws: &mut Workspace, db: &str) -> crate::Result<()> {
    renew_where(ws, db, &|_, _| true)
}

/// [`renew`], for the cards `reach` accepts (workspace, card).
pub fn renew_where(ws: &mut Workspace, db: &str, reach: &dyn Fn(&Workspace, &str) -> bool) -> crate::Result<()> {
    repeat_where(ws, db, reach)?;
    crate::board_rules::apply(ws, db, reach)
}

fn repeat_where(ws: &mut Workspace, db: &str, reach: &dyn Fn(&Workspace, &str) -> bool) -> crate::Result<()> {
    if ws.is_locked(&DocId::Database(db.to_string())) {
        return Ok(());
    }
    let Some(d) = ws.dbs.get(db).filter(|d| d.schema.trashed.is_none()) else { return Ok(()) };
    let Some(status) = d.schema.properties.iter().find(|p| p.kind == PropKind::Status).cloned() else {
        return Ok(());
    };
    let open = status
        .options
        .iter()
        .find(|o| o.group == Some(StatusGroup::ToDo))
        .or_else(|| status.options.first())
        .map(|o| o.name.clone());
    // a board with no open list has nowhere to take the card back to
    let Some(open) = open.filter(|n| status.option(n).and_then(|o| o.group) != Some(StatusGroup::Complete)) else {
        return Ok(());
    };
    let finished: Vec<String> = d
        .live_rows()
        .filter(|r| !r.meta.repeat.is_empty() && !r.meta.locked)
        .filter(|r| database::is_complete(&status, r))
        .map(|r| r.meta.id.clone())
        .collect();
    let due = due_prop(&d.schema).cloned();
    let today = jiff::ZonedDateTime::now().date();
    for rid in finished {
        if !reach(ws, &rid) {
            continue;
        }
        let Some(row) = ws.dbs.get_mut(db).and_then(|d| d.rows.get_mut(&rid)) else { continue };
        let (repeat, reminder) = (row.meta.repeat.clone(), row.meta.reminder.clone());
        let Some(rule) = Repeat::parse(&repeat) else { continue };
        let monthly = rule.unit == Unit::Month;
        // counted from the day of completion, not from the day the card was dated for
        let completed = rule.after.then(|| changed_day(row));
        row.set_value(&status, PropValue::Select(open.clone()));
        row.meta.completed.clear();
        // the reminder follows the day of the card: by as many days as the card moves
        let mut moved_by = None;
        let mut dated = None;
        if let Some(p) = &due {
            let value = row.value(p).display();
            let was: Option<jiff::civil::Date> = value.get(..10).and_then(|s| s.parse().ok());
            let (day, stored) = match completed {
                Some(done) => (rule.step(done, done.day().unsigned_abs()), 0),
                None => {
                    let from = was.unwrap_or(today);
                    let wanted = anchor(from, row.meta.repeat_day);
                    (next_day(from, &repeat, wanted, today), if monthly { wanted } else { 0 })
                }
            };
            row.meta.repeat_day = stored;
            if let Some(day) = day {
                let time = value.get(10..).unwrap_or_default();
                row.set_value(p, PropValue::Date(format!("{day}{time}")));
                moved_by = was.map(|was| (was, day));
                dated = Some(day);
            }
        }
        for b in &mut row.blocks {
            if let BlockKind::Todo { checked } = &mut b.kind {
                *checked = false;
            }
        }
        let reminded = reminder.get(..10).and_then(|s| s.parse().ok()).filter(|_| monthly);
        row.meta.remind_day = reminded.map_or(0, |day| anchor(day, row.meta.remind_day));
        row.meta.progress = 0;
        // counted from completion, a reminder that already rang and moved past the card's old day is
        // put on the new one
        let rang = |was: jiff::civil::Date| reminder.get(..10).is_some_and(|d| d > was.to_string().as_str());
        match (moved_by, dated) {
            (Some((was, day)), _) if rule.after && rang(was) => {
                row.meta.reminder = format!("{day}{}", reminder.get(10..).unwrap_or_default());
            }
            (Some((was, day)), _) => row.meta.reminder = shifted(&reminder, was, day).unwrap_or(reminder),
            (None, Some(day)) if rule.after && !reminder.is_empty() => {
                row.meta.reminder = format!("{day}{}", reminder.get(10..).unwrap_or_default());
            }
            _ => {}
        }
        // the date of the change stays that of the completion: two computers write the same file
        ws.save_row(db, &rid)?;
    }
    Ok(())
}

/// Take a card to another board, with its fields of the same name and kind. The original goes to the trash.
pub fn move_card(ws: &mut Workspace, from: &str, row: &str, to: &str) -> crate::Result<String> {
    let missing = || crate::Error::NotFound(row.to_string());
    let source = ws.dbs.get(from).ok_or_else(missing)?;
    let card = source.rows.get(row).ok_or_else(missing)?.clone();
    let fields: Vec<(Property, PropValue)> = source
        .schema
        .properties
        .iter()
        .filter(|p| !matches!(p.kind, PropKind::Title | PropKind::Relation | PropKind::UniqueId))
        .map(|p| (p.clone(), card.value(p)))
        .filter(|(_, v)| *v != PropValue::Empty)
        .collect();
    let roles = roles(&source.schema, &card);
    let new = ws.add_row(to, None, &card.meta.title)?;
    let Some(target) = ws.dbs.get_mut(to) else { return Err(missing()) };
    let mut values = Vec::new();
    for (p, value) in fields {
        let Some(q) = target.schema.properties.iter_mut().find(|q| q.name == p.name && q.kind == p.kind) else {
            continue;
        };
        if q.kind.has_options() {
            let chosen = match &value {
                PropValue::Select(s) => vec![s.clone()],
                PropValue::Multi(m) => m.clone(),
                _ => Vec::new(),
            };
            for name in chosen.iter().filter(|n| q.option(n).is_none()).cloned().collect::<Vec<_>>() {
                if let Some(o) = p.option(&name) {
                    q.options.push(o.clone());
                }
            }
        }
        values.push((q.clone(), value));
    }
    if let Some(r) = target.rows.get_mut(&new) {
        for (p, value) in values {
            r.set_value(&p, value);
        }
        r.blocks = card.blocks.clone();
        r.meta.icon = card.meta.icon.clone();
        r.meta.cover = card.meta.cover.clone();
        r.meta.reminder = card.meta.reminder.clone();
        r.meta.progress = card.meta.progress;
        r.meta.repeat = card.meta.repeat.clone();
        r.meta.repeat_day = card.meta.repeat_day;
        r.meta.duration = card.meta.duration;
        r.meta.completed = card.meta.completed.clone();
        r.meta.remind_day = card.meta.remind_day;
        r.touch();
    }
    set_roles(ws, to, &new, roles)?;
    ws.save_schema(to)?;
    ws.save_row(to, &new)?;
    retie(ws, &format!("{CARD_URL}{from}/{row})"), &format!("{CARD_URL}{to}/{new})"))?;
    ws.trash_doc(&DocId::Row(from.to_string(), row.to_string()))?;
    Ok(new)
}

/// Lines tied to a card that changed boards follow it to its new address.
fn retie(ws: &mut Workspace, old: &str, new: &str) -> crate::Result<()> {
    let holds = |blocks: &[Block]| blocks.iter().any(|b| b.text.contains(old));
    let mut docs: Vec<DocId> =
        ws.pages.iter().filter(|(_, p)| holds(&p.blocks)).map(|(id, _)| DocId::Page(id.clone())).collect();
    for (db, d) in &ws.dbs {
        docs.extend(d.rows.iter().filter(|(_, r)| holds(&r.blocks)).map(|(id, _)| DocId::Row(db.clone(), id.clone())));
    }
    for doc in docs {
        if ws.is_locked(&doc) {
            continue;
        }
        if let Some(blocks) = ws.blocks_mut(&doc) {
            for b in blocks.iter_mut().filter(|b| b.text.contains(old)) {
                b.text = b.text.replace(old, new);
            }
        }
        ws.save(&doc)?;
    }
    Ok(())
}

/// Lowercase without accents, typographic apostrophes or the punctuation that ends a word.
pub fn fold(word: &str) -> String {
    word.trim_end_matches([',', ';', '.'])
        .chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'à' | 'â' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'î' | 'ï' => 'i',
            'ô' | 'ö' => 'o',
            'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            '’' => '\'',
            c => c,
        })
        .collect()
}

/// What a card says by the part it plays, whatever the fields of its board are called.
#[derive(Default)]
struct Roles {
    group: Option<StatusGroup>,
    due: Option<String>,
    labels: Vec<String>,
    priority: Option<u8>,
}

fn roles(schema: &database::Schema, row: &database::Row) -> Roles {
    let status = schema.properties.iter().find(|p| p.kind == PropKind::Status);
    let labels = labels_prop(schema, "").map(|p| chosen(row, p));
    Roles {
        group: status.and_then(|p| p.option(&row.value(p).display())).and_then(|o| o.group),
        due: due_prop(schema).and_then(|p| match row.value(p) {
            PropValue::Date(s) => Some(s),
            _ => None,
        }),
        labels: labels.unwrap_or_default(),
        priority: level_of(schema, row),
    }
}

fn chosen(row: &database::Row, p: &Property) -> Vec<String> {
    match row.value(p) {
        PropValue::Select(s) if !s.is_empty() => vec![s],
        PropValue::Multi(v) => v,
        _ => Vec::new(),
    }
}

/// Add a standard field to a board, named in its language.
fn new_field(ws: &mut Workspace, db: &str, kind: PropKind, name: &str) -> crate::Result<Option<Property>> {
    let id = ws.add_property(db, name, kind)?;
    Ok(ws.dbs.get(db).and_then(|d| d.schema.prop(&id)).cloned())
}

/// Give a card arriving on a board what it was missing for lack of a field of the same name.
/// The values are set on the row and its schema; the caller saves both.
fn set_roles(ws: &mut Workspace, db: &str, rid: &str, roles: Roles) -> crate::Result<()> {
    let missing = || crate::Error::NotFound(rid.to_string());
    let schema = ws.dbs.get(db).ok_or_else(missing)?.schema.clone();
    let row = ws.dbs[db].rows.get(rid).ok_or_else(missing)?.clone();
    let french = schema.properties.iter().any(|p| p.name == DUE[0]);
    let at = usize::from(!french);
    let mut values: Vec<(Property, PropValue)> = Vec::new();
    if let Some(p) = schema.properties.iter().find(|p| p.kind == PropKind::Status) {
        let wanted = roles.group.unwrap_or(StatusGroup::ToDo);
        if p.option(&row.value(p).display()).and_then(|o| o.group) != Some(wanted)
            && let Some(o) = p.options.iter().find(|o| o.group == Some(wanted)).or_else(|| p.options.first())
        {
            values.push((p.clone(), PropValue::Select(o.name.clone())));
        }
    }
    let there = self::roles(&schema, &row);
    if let (Some(due), None) = (roles.due, there.due) {
        let field = match due_prop(&schema) {
            Some(p) => Some(p.clone()),
            None => new_field(ws, db, PropKind::Date, DUE[at])?,
        };
        values.extend(field.map(|p| (p, PropValue::Date(due))));
    }
    if there.labels.is_empty() && !roles.labels.is_empty() {
        let field = match labels_prop(&schema, "") {
            Some(p) => Some(p.clone()),
            None => new_field(ws, db, PropKind::MultiSelect, LABELS[at])?,
        };
        if let Some(mut p) = field {
            // "urgent" is the label "Urgent" the board already has
            let names: Vec<String> = roles
                .labels
                .iter()
                .map(|l| p.options.iter().find(|o| fold(&o.name) == fold(l)).map_or(l.clone(), |o| o.name.clone()))
                .collect();
            for name in &names {
                if p.option(name).is_none() {
                    let color = COLORS[(p.options.len() + 1) % COLORS.len()].to_string();
                    p.options.push(SelectOption { name: name.clone(), color, group: None });
                }
            }
            put_field(ws, db, &p);
            let value = match (p.kind, names.first()) {
                (PropKind::Select, Some(first)) => PropValue::Select(first.clone()),
                _ => PropValue::Multi(names),
            };
            values.push((p, value));
        }
    }
    if let (Some(level), None) = (roles.priority, there.priority) {
        let field = match priority_prop(&schema) {
            Some(p) => Some(p.clone()),
            None => new_field(ws, db, PropKind::Select, PRIORITY[at])?,
        };
        if let Some(mut p) = field {
            if p.options.is_empty() {
                for (names, color) in LEVELS.iter().zip(["red", "orange", "blue"]) {
                    p.options.push(SelectOption { name: names[at].into(), color: color.into(), group: None });
                }
                put_field(ws, db, &p);
            }
            let place = usize::from(level).min(p.options.len().saturating_sub(1));
            let o = p.options.iter().find(|o| level_named(&o.name) == Some(level)).or_else(|| p.options.get(place));
            if let Some(name) = o.map(|o| o.name.clone()) {
                values.push((p, PropValue::Select(name)));
            }
        }
    }
    if let Some(r) = ws.dbs.get_mut(db).and_then(|d| d.rows.get_mut(rid)) {
        for (p, v) in values {
            r.set_value(&p, v);
        }
    }
    Ok(())
}

fn put_field(ws: &mut Workspace, db: &str, p: &Property) {
    if let Some(q) = ws.dbs.get_mut(db).and_then(|d| d.schema.properties.iter_mut().find(|q| q.id == p.id)) {
        *q = p.clone();
    }
}

// ------------------------------------------------------------------ lists of a board

/// The property whose choices are the lists of a board: the one its board view groups by.
pub fn list_prop(schema: &database::Schema) -> Option<&Property> {
    schema
        .views
        .iter()
        .find(|v| v.kind == ViewKind::Board)
        .and_then(|v| database::group_prop(schema, v))
        .or_else(|| schema.properties.iter().find(|p| p.kind == PropKind::Status))
        .filter(|p| matches!(p.kind, PropKind::Status | PropKind::Select))
}

fn lists_of(ws: &Workspace, db: &str) -> crate::Result<Property> {
    ws.ensure_unlocked(&DocId::Database(db.to_string()))?;
    let d = ws.dbs.get(db).ok_or_else(|| crate::Error::NotFound(db.into()))?;
    list_prop(&d.schema).cloned().ok_or_else(|| crate::Error::Invalid("this database has no lists".into()))
}

fn list_index(p: &Property, name: &str) -> crate::Result<usize> {
    p.options.iter().position(|o| o.name.eq_ignore_ascii_case(name)).ok_or_else(|| {
        let names: Vec<&str> = p.options.iter().map(|o| o.name.as_str()).collect();
        crate::Error::Invalid(format!("no list {name}; lists are {}", names.join(", ")))
    })
}

fn free_name(p: &Property, name: &str, except: Option<usize>) -> crate::Result<String> {
    let name = name.trim();
    let taken = p.options.iter().enumerate().any(|(i, o)| Some(i) != except && o.name.eq_ignore_ascii_case(name));
    if name.is_empty() || taken {
        return Err(crate::Error::Invalid("the name of a list is empty or already used".into()));
    }
    Ok(name.to_string())
}

/// Save the order of the lists, and let every board view follow it.
fn save_lists(ws: &mut Workspace, db: &str, p: &Property) -> crate::Result<()> {
    put_field(ws, db, p);
    if let Some(d) = ws.dbs.get_mut(db) {
        let order: Vec<String> = p.options.iter().map(|o| o.name.clone()).collect();
        let schema = d.schema.clone();
        for v in d.schema.views.iter_mut().filter(|v| !v.columns.is_empty()) {
            if database::group_prop(&schema, v).is_some_and(|g| g.id == p.id) {
                // the column of the cards without a list keeps its place in front
                let none = v.columns.iter().any(|c| c.is_empty());
                v.columns = none.then(String::new).into_iter().chain(order.iter().cloned()).collect();
            }
        }
    }
    ws.save_schema(db)
}

pub fn add_list(
    ws: &mut Workspace,
    db: &str,
    name: &str,
    at: Option<usize>,
    group: Option<StatusGroup>,
) -> crate::Result<()> {
    let mut p = lists_of(ws, db)?;
    let name = free_name(&p, name, None)?;
    let group = (p.kind == PropKind::Status).then(|| group.unwrap_or(StatusGroup::InProgress));
    let at = at.unwrap_or(p.options.len()).min(p.options.len());
    p.options.insert(at, SelectOption { name, color: "gray".into(), group });
    save_lists(ws, db, &p)
}

pub fn move_list(ws: &mut Workspace, db: &str, name: &str, to: usize) -> crate::Result<()> {
    let mut p = lists_of(ws, db)?;
    let from = list_index(&p, name)?;
    let o = p.options.remove(from);
    p.options.insert(to.min(p.options.len()), o);
    save_lists(ws, db, &p)
}

/// Cards and templates holding the list `old` now hold `new`, or none.
fn carry_list(ws: &mut Workspace, db: &str, p: &Property, old: &str, new: Option<&str>) -> crate::Result<()> {
    let value = || new.map_or(PropValue::Empty, |n| PropValue::Select(n.to_string()));
    let holds = |r: &database::Row| r.value(p).display() == old;
    let Some(d) = ws.dbs.get_mut(db) else { return Ok(()) };
    let (mut rows, mut templates) = (Vec::new(), Vec::new());
    for (id, r) in d.rows.iter_mut().filter(|(_, r)| holds(r)) {
        r.set_value(p, value());
        r.touch();
        rows.push(id.clone());
    }
    for (id, r) in d.templates.iter_mut().filter(|(_, r)| holds(r)) {
        r.set_value(p, value());
        templates.push(id.clone());
    }
    for id in rows {
        ws.save_row(db, &id)?;
    }
    for id in templates {
        ws.save_template(db, &id)?;
    }
    Ok(())
}

/// A locked card cannot follow, so the list cannot change under it.
fn no_locked_card(ws: &Workspace, db: &str, p: &Property, name: &str) -> crate::Result<()> {
    let found = ws
        .dbs
        .get(db)
        .into_iter()
        .flat_map(|d| d.rows.values())
        .find(|r| r.meta.locked && r.value(p).display() == name);
    found.map_or(Ok(()), |r| Err(crate::Error::Locked(r.meta.title.clone())))
}

pub fn rename_list(ws: &mut Workspace, db: &str, name: &str, new: &str) -> crate::Result<()> {
    let mut p = lists_of(ws, db)?;
    let i = list_index(&p, name)?;
    let new = free_name(&p, new, Some(i))?;
    let old = p.options[i].name.clone();
    no_locked_card(ws, db, &p, &old)?;
    p.options[i].name = new.clone();
    if let Some(d) = ws.dbs.get_mut(db) {
        for c in d.schema.views.iter_mut().flat_map(|v| v.columns.iter_mut()).filter(|c| **c == old) {
            c.clone_from(&new);
        }
    }
    save_lists(ws, db, &p)?;
    carry_list(ws, db, &p, &old, Some(&new))
}

/// Remove a list. Its cards go to `move_to`, which is needed when it holds any.
pub fn delete_list(ws: &mut Workspace, db: &str, name: &str, move_to: Option<&str>) -> crate::Result<usize> {
    let mut p = lists_of(ws, db)?;
    let i = list_index(&p, name)?;
    let old = p.options[i].clone();
    let target = match move_to {
        Some(t) => Some(p.options[list_index(&p, t)?].name.clone()),
        None => None,
    };
    if target.as_deref() == Some(old.name.as_str()) {
        return Err(crate::Error::Invalid("the cards cannot move to the list being removed".into()));
    }
    let cards = ws.dbs[db].rows.values().filter(|r| r.value(&p).display() == old.name).count();
    if cards > 0 && target.is_none() {
        return Err(crate::Error::Invalid(format!("{} holds {cards} card(s); give move_to", old.name)));
    }
    // a board keeps a list for new cards and one for completed ones
    for (group, what) in [(StatusGroup::ToDo, "to do"), (StatusGroup::Complete, "completed")] {
        if old.group == Some(group) && p.options.iter().filter(|o| o.group == Some(group)).count() == 1 {
            return Err(crate::Error::Invalid(format!("{} is the only {what} list of the board", old.name)));
        }
    }
    no_locked_card(ws, db, &p, &old.name)?;
    carry_list(ws, db, &p, &old.name, target.as_deref())?;
    p.options.remove(i);
    if let Some(d) = ws.dbs.get_mut(db) {
        for v in &mut d.schema.views {
            v.columns.retain(|c| *c != old.name);
        }
    }
    save_lists(ws, db, &p)?;
    Ok(cards)
}
