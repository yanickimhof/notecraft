//! Dated cards as a calendar file (iCalendar, RFC 5545). A locked card, or one of a locked board,
//! is left out altogether: nothing of it reaches the file.

use crate::database::{PropKind, PropValue, StatusGroup};
use crate::kanban::due_prop;
use crate::workspace::{DocId, Workspace};

/// Length given to an event that has a time of day.
const MINUTES: i64 = 30;
/// Longest line of the format, in bytes, its end not counted.
const LINE: usize = 75;

#[derive(Debug, Default, PartialEq)]
pub struct Calendar {
    pub text: String,
    pub events: usize,
    /// Dated cards left out because they are locked.
    pub locked: usize,
}

/// The cards of a board still to be done, archived ones aside, as (database, card).
pub fn board_cards(ws: &Workspace, db: &str) -> Vec<(String, String)> {
    let Some(d) = ws.dbs.get(db).filter(|d| d.schema.trashed.is_none()) else { return Vec::new() };
    let status = d.schema.properties.iter().find(|p| p.kind == PropKind::Status);
    let done = |r: &crate::database::Row| {
        status.and_then(|s| s.option(&r.value(s).display())).and_then(|o| o.group) == Some(StatusGroup::Complete)
    };
    let open = d.live_rows().filter(|r| !r.meta.archived && !done(r));
    open.map(|r| (db.to_string(), r.meta.id.clone())).collect()
}

/// A calendar of the cards among `cards` that have a date. `name` is the name shown for it.
pub fn calendar(ws: &Workspace, cards: &[(String, String)], name: &str, now: jiff::Timestamp) -> Calendar {
    let mut out = Calendar::default();
    let stamp = now.strftime("%Y%m%dT%H%M%SZ").to_string();
    for head in ["BEGIN:VCALENDAR", "VERSION:2.0", "PRODID:-//NoteCraft//Cards//EN", "CALSCALE:GREGORIAN"] {
        line(&mut out.text, head);
    }
    line(&mut out.text, &format!("X-WR-CALNAME:{}", escape(name)));
    let mut seen = std::collections::HashSet::new();
    for (db, rid) in cards {
        let Some(d) = ws.dbs.get(db).filter(|d| d.schema.trashed.is_none()) else { continue };
        let Some(row) = d.rows.get(rid).filter(|r| r.meta.trashed.is_none()) else { continue };
        let Some(PropValue::Date(due)) = due_prop(&d.schema).map(|p| row.value(p)) else { continue };
        let Some(day) = due.get(..10).and_then(|s| s.parse::<jiff::civil::Date>().ok()) else { continue };
        if !seen.insert(rid) {
            continue;
        }
        if ws.is_locked(&DocId::Row(db.clone(), rid.clone())) {
            out.locked += 1;
            continue;
        }
        let time = due.get(11..16).and_then(|s| s.parse::<jiff::civil::Time>().ok());
        line(&mut out.text, "BEGIN:VEVENT");
        // the id of the card: the same event again on the next export
        let uid: String = rid.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').collect();
        line(&mut out.text, &format!("UID:{uid}@notecraft"));
        line(&mut out.text, &format!("DTSTAMP:{stamp}"));
        match time {
            // without a zone: the hour written on the card, wherever the calendar is read
            Some(t) => {
                let start = day.to_datetime(t);
                let end = start.checked_add(jiff::Span::new().minutes(MINUTES)).unwrap_or(start);
                line(&mut out.text, &format!("DTSTART:{}", start.strftime("%Y%m%dT%H%M%S")));
                line(&mut out.text, &format!("DTEND:{}", end.strftime("%Y%m%dT%H%M%S")));
            }
            None => {
                let end = day.tomorrow().unwrap_or(day);
                line(&mut out.text, &format!("DTSTART;VALUE=DATE:{}", day.strftime("%Y%m%d")));
                line(&mut out.text, &format!("DTEND;VALUE=DATE:{}", end.strftime("%Y%m%d")));
            }
        }
        let title = if row.meta.title.trim().is_empty() { "Untitled" } else { row.meta.title.trim() };
        line(&mut out.text, &format!("SUMMARY:{}", escape(title)));
        if !d.schema.title.is_empty() {
            line(&mut out.text, &format!("DESCRIPTION:{}", escape(&d.schema.title)));
        }
        line(&mut out.text, "END:VEVENT");
        out.events += 1;
    }
    line(&mut out.text, "END:VCALENDAR");
    out
}

/// A text value: its separators protected, line breaks written as `\n`, other controls dropped.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.replace("\r\n", "\n").chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            ';' => out.push_str("\\;"),
            ',' => out.push_str("\\,"),
            '\n' | '\r' | '\u{2028}' | '\u{2029}' => out.push_str("\\n"),
            '\t' => out.push(' '),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

/// Add a line, folded so that none is over [`LINE`] bytes and no character is cut.
fn line(out: &mut String, text: &str) {
    let mut used = 0;
    for c in text.chars() {
        if used + c.len_utf8() > LINE {
            out.push_str("\r\n ");
            used = 1;
        }
        out.push(c);
        used += c.len_utf8();
    }
    out.push_str("\r\n");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::database::PropKind;

    #[test]
    fn dated_cards_become_events_and_locked_ones_stay_out() {
        let dir = tempfile::tempdir().unwrap();
        let mut ws = Workspace::open(dir.path().join("w")).unwrap();
        let db = ws.create_database(None, "Home, garden").unwrap();
        let date = ws.add_property(&db, "Due date", PropKind::Date).unwrap();
        let date = ws.dbs[&db].schema.prop(&date).unwrap().clone();
        let hostile = format!("a;b,c\\d\r\nEND:VEVENT\u{7}{}", "é".repeat(100));
        let add = |ws: &mut Workspace, title: &str, due: &str, locked: bool| {
            let id = ws.add_row(&db, None, title).unwrap();
            let row = ws.dbs.get_mut(&db).unwrap().rows.get_mut(&id).unwrap();
            row.set_value(&date, PropValue::Date(due.to_string()));
            row.meta.locked = locked;
            id
        };
        let day = add(&mut ws, &hostile, "2027-01-31", false);
        add(&mut ws, "Call", "2027-12-31T23:45", false);
        add(&mut ws, "kept to myself", "2027-01-05", true);
        add(&mut ws, "no date", "", false);
        add(&mut ws, "bad date", "2027-13-45Té", false);
        let cards = board_cards(&ws, &db);
        let now: jiff::Timestamp = "2027-01-02T10:00:00Z".parse().unwrap();
        let cal = calendar(&ws, &cards, "Home, garden", now);
        assert_eq!((cal.events, cal.locked), (2, 1));
        let text = cal.text;
        assert!(!text.contains("myself"));
        assert!(text.split("\r\n").all(|l| l.len() <= LINE && !l.contains(['\r', '\n'])));
        let unfolded = text.replace("\r\n ", "");
        assert_eq!(unfolded.matches("\r\nEND:VEVENT\r\n").count(), 2);
        assert!(unfolded.contains("SUMMARY:a\\;b\\,c\\\\d\\nEND:VEVENT"));
        assert!(unfolded.contains(&format!("UID:{day}@notecraft\r\n")));
        assert!(unfolded.contains("DTSTART;VALUE=DATE:20270131\r\nDTEND;VALUE=DATE:20270201\r\n"));
        assert!(unfolded.contains("DTSTART:20271231T234500\r\nDTEND:20280101T001500\r\n"));
        assert!(unfolded.contains("DESCRIPTION:Home\\, garden\r\n"));
        assert_eq!(calendar(&ws, &cards, "Home, garden", now).text, text);
    }
}
