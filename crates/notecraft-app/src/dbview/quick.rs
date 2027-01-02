//! What a typed line sets on a new card, and the priority of cards.

use super::card::{add_label, day_label, new_field, with_time, DUE, LABELS};
use super::*;
use crate::capture::{fold, Typed};

const PRIORITY: [&str; 2] = ["Priorité", "Priority"];
const LEVELS: [[&str; 2]; 3] = [["Haute", "High"], ["Moyenne", "Medium"], ["Basse", "Low"]];
const LEVEL_COLORS: [&str; 3] = ["red", "orange", "blue"];

/// The field holding the priority of a board, if it has one.
pub(super) fn priority_prop(schema: &database::Schema) -> Option<&Property> {
    schema.properties.iter().find(|p| p.kind == PropKind::Select && PRIORITY.contains(&p.name.as_str()))
}

/// The level an option stands for by its name, in either language.
fn level_named(name: &str) -> Option<u8> {
    let name = fold(name);
    LEVELS.iter().position(|names| names.iter().any(|n| fold(n) == name)).map(|i| i as u8)
}

/// 0 high, 1 medium, 2 low: by the name of the chosen option; by its place in the field when the
/// board has its own words.
pub(super) fn level_of(schema: &database::Schema, row: &database::Row) -> Option<u8> {
    let p = priority_prop(schema)?;
    let chosen = row.value(p).display();
    let at = p.options.iter().position(|o| o.name == chosen)?;
    if p.options.iter().any(|o| level_named(&o.name).is_some()) {
        level_named(&chosen)
    } else {
        Some(at.min(2) as u8)
    }
}

pub(super) fn level_name(level: u8, lang: Lang) -> &'static str {
    LEVELS[usize::from(level.min(2))][usize::from(lang != Lang::Fr)]
}

pub(super) fn level_color(level: u8, pal: &Palette) -> Color32 {
    pal.option_tokens(LEVEL_COLORS[usize::from(level.min(2))]).2
}

/// The title of a card, its priority said in front of it: "!!!" high, "!!" medium, "!" low.
pub(super) fn titled(level: Option<u8>, title: &str, size: f32, pal: &Palette) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    let format = |color| egui::TextFormat { font_id: FontId::proportional(size), color, ..Default::default() };
    if let Some(level) = level {
        job.append(["!!!", "!!", "!"][usize::from(level.min(2))], 0.0, format(level_color(level, pal)));
        job.append(title, 6.0, format(pal.text));
    } else {
        job.append(title, 0.0, format(pal.text));
    }
    job
}

/// Give a card a priority, or none. The field is added to the board the first time.
pub(super) fn set_priority(
    ws: &mut Workspace,
    db: &str,
    rid: &str,
    level: Option<u8>,
    lang: Lang,
    actions: &mut Vec<DbAction>,
) {
    let existing = priority_prop(&ws.dbs[db].schema).cloned();
    let Some(level) = level else {
        if let Some(p) = existing {
            set_row_value(ws, db, rid, &p, PropValue::Empty, actions);
        }
        return;
    };
    let prop = existing.or_else(|| new_field(ws, db, PropKind::Select, PRIORITY, lang, actions));
    let Some(prop) = prop else { return };
    if prop.options.is_empty() {
        if let Some(p) = ws.dbs.get_mut(db).and_then(|d| d.schema.properties.iter_mut().find(|p| p.id == prop.id)) {
            for (i, names) in LEVELS.iter().enumerate() {
                let name = names[usize::from(lang != Lang::Fr)].to_string();
                p.options.push(SelectOption { name, color: LEVEL_COLORS[i].to_string(), group: None });
            }
        }
        if let Err(e) = ws.save_schema(db) {
            actions.push(DbAction::Error(e.to_string()));
        }
    }
    let Some(prop) = ws.dbs[db].schema.prop(&prop.id).cloned() else { return };
    let i = usize::from(level).min(prop.options.len().saturating_sub(1));
    if let Some(o) = prop.options.iter().find(|o| level_named(&o.name) == Some(level)).or_else(|| prop.options.get(i)) {
        set_row_value(ws, db, rid, &prop, PropValue::Select(o.name.clone()), actions);
    }
}

/// Put the day, the hour, the labels and the priority that were typed on a card.
pub(super) fn apply(
    ws: &mut Workspace,
    db: &str,
    rid: &str,
    typed: &Typed,
    day: Option<jiff::civil::Date>,
    lang: Lang,
    actions: &mut Vec<DbAction>,
) {
    if let Some(day) = day {
        let existing = super::card::due_prop(&ws.dbs[db].schema).cloned();
        if let Some(p) = existing.or_else(|| new_field(ws, db, PropKind::Date, DUE, lang, actions)) {
            set_row_value(ws, db, rid, &p, PropValue::Date(with_time(day, typed.time.as_deref())), actions);
        }
    }
    if !typed.labels.is_empty() {
        let existing = super::card::labels_prop(&ws.dbs[db].schema, "").cloned();
        if let Some(p) = existing.or_else(|| new_field(ws, db, PropKind::MultiSelect, LABELS, lang, actions)) {
            for label in &typed.labels {
                // "#urgent" is the label "Urgent" the board already has
                let known = ws.dbs[db]
                    .schema
                    .prop(&p.id)
                    .and_then(|p| p.options.iter().find(|o| fold(&o.name) == fold(label)).map(|o| o.name.clone()));
                add_label(ws, db, rid, &p.id, known.as_deref().unwrap_or(label), actions);
            }
        }
    }
    if typed.priority.is_some() {
        set_priority(ws, db, rid, typed.priority, lang, actions);
    }
}

/// What was understood beside the title, said back before the card is made.
pub(super) fn understood(typed: &Typed, today: jiff::civil::Date, pal: &Palette, lang: Lang) -> Vec<String> {
    let mut parts = Vec::new();
    if let Some(board) = &typed.board {
        parts.push(board.clone());
    }
    if let Some(day) = typed.day {
        let mut text = day_label(day, today, pal, lang).0;
        if let Some(time) = &typed.time {
            text = format!("{text} {time}");
        }
        parts.push(text);
    }
    parts.extend(typed.labels.iter().map(|l| format!("#{l}")));
    if let Some(level) = typed.priority {
        parts.push(format!("{} {}", tr(lang, "card_priority"), level_name(level, lang).to_lowercase()));
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capture::read;
    use jiff::civil::date;

    #[test]
    fn a_typed_line_sets_the_fields_of_its_card() {
        let dir = tempfile::tempdir().unwrap();
        let mut ws = Workspace::open(dir.path().join("w")).unwrap();
        let db = ws.create_database(None, "Work").unwrap();
        let rid = ws.add_row(&db, None, "x").unwrap();
        let mut actions = Vec::new();
        let typed = read("Ring tomorrow 9h #urgent !2", date(2027, 1, 2), &[]);
        apply(&mut ws, &db, &rid, &typed, typed.day, Lang::En, &mut actions);
        assert!(actions.is_empty());
        let schema = ws.dbs[&db].schema.clone();
        let row = &ws.dbs[&db].rows[&rid];
        let due = super::super::card::due_prop(&schema).unwrap();
        assert_eq!(row.value(due).display(), "2027-01-03T09:00");
        assert_eq!(level_of(&schema, row), Some(1));
        let labels = schema.properties.iter().find(|p| p.kind == PropKind::MultiSelect).unwrap();
        assert_eq!(row.value(labels).display(), "urgent");
        set_priority(&mut ws, &db, &rid, None, Lang::En, &mut actions);
        assert_eq!(level_of(&ws.dbs[&db].schema, &ws.dbs[&db].rows[&rid]), None);
    }
}
