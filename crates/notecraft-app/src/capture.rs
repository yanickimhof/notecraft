//! What a line typed for a new task says beside its title: a day, an hour, a board, labels and a
//! priority, in French or English. Days and hours are only read at the start or the end of the
//! line, so that "the report of Friday" keeps its words.

use jiff::Span;
use jiff::civil::{Date, Weekday};
use notecraft_core::card_time::parse_duration;

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Typed {
    pub title: String,
    pub day: Option<Date>,
    /// `HH:MM`.
    pub time: Option<String>,
    /// The word after `@`, when it names a board.
    pub board: Option<String>,
    pub labels: Vec<String>,
    /// 0 high, 1 medium, 2 low.
    pub priority: Option<u8>,
    /// Minutes, said as `~30m`, `~2h` or `~1h30`.
    pub duration: Option<u32>,
}

#[cfg(test)]
impl Typed {
    /// Nothing was understood beside the title.
    pub fn is_plain(&self) -> bool {
        self.day.is_none()
            && self.time.is_none()
            && self.board.is_none()
            && self.labels.is_empty()
            && self.priority.is_none()
            && self.duration.is_none()
    }
}

pub use notecraft_core::kanban::fold;

fn later(today: Date, days: i64) -> Option<Date> {
    today.checked_add(Span::new().try_days(days).ok()?).ok()
}

fn weekday(word: &str) -> Option<Weekday> {
    Some(match word {
        "lundi" | "monday" => Weekday::Monday,
        "mardi" | "tuesday" => Weekday::Tuesday,
        "mercredi" | "wednesday" => Weekday::Wednesday,
        "jeudi" | "thursday" => Weekday::Thursday,
        "vendredi" | "friday" => Weekday::Friday,
        "samedi" | "saturday" => Weekday::Saturday,
        "dimanche" | "sunday" => Weekday::Sunday,
        _ => return None,
    })
}

/// The next such day, a week from now when it is today.
fn next(today: Date, day: Weekday) -> Option<Date> {
    let gap = i64::from(day.to_monday_zero_offset()) - i64::from(today.weekday().to_monday_zero_offset());
    later(today, (gap - 1).rem_euclid(7) + 1)
}

/// `12.01`, `12.01.2027` or `2027-01-12`; without a year, the next such day.
fn written(word: &str, today: Date) -> Option<Date> {
    if word.len() == 10 && word.as_bytes().get(4) == Some(&b'-') {
        return word.parse().ok();
    }
    let parts: Vec<&str> = word.split('.').collect();
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    // the month takes two digits, so that "version 1.2" stays a version
    if !(2..=3).contains(&parts.len()) || !parts.iter().all(|p| digits(p)) || parts[1].len() != 2 {
        return None;
    }
    let (d, m): (i8, i8) = (parts[0].parse().ok()?, parts[1].parse().ok()?);
    let on = |year: i16| Date::new(year, m, d).ok();
    match parts.get(2) {
        Some(y) if y.len() == 4 => on(y.parse().ok()?),
        Some(_) => None,
        None => on(today.year()).filter(|x| *x >= today).or_else(|| on(today.year() + 1)),
    }
}

/// `14h`, `14h30`, `14:30`, `2pm` or `2:30pm`.
fn hour(word: &str) -> Option<String> {
    let (body, half) = match (word.strip_suffix("am"), word.strip_suffix("pm")) {
        (Some(b), _) => (b, Some(0)),
        (_, Some(b)) => (b, Some(12)),
        _ => (word, None),
    };
    let (h, m) = match body.split_once(['h', ':']) {
        Some((h, m)) => (h, if m.is_empty() { "0" } else { m }),
        // a bare number is an hour only with am or pm
        None if half.is_some() => (body, "0"),
        None => return None,
    };
    let digits = |s: &str| (1..=2).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit());
    if !digits(h) || !digits(m) || (body.contains(':') && m.len() != 2) {
        return None;
    }
    let (mut h, m): (u8, u8) = (h.parse().ok()?, m.parse().ok()?);
    if let Some(half) = half {
        if !(1..=12).contains(&h) {
            return None;
        }
        h = h % 12 + half;
    }
    (h < 24 && m < 60).then(|| format!("{h:02}:{m:02}"))
}

type Moment = (Option<Date>, Option<String>);

/// What these words say as a whole, if they are a day or an hour.
fn moment(words: &[String], today: Date) -> Option<Moment> {
    let w: Vec<&str> = words.iter().map(String::as_str).collect();
    let day = |d: Option<Date>| d.map(|d| (Some(d), None));
    match w.as_slice() {
        ["aujourd'hui" | "aujourdhui" | "today"] => day(Some(today)),
        ["demain" | "tomorrow"] => day(later(today, 1)),
        ["apres-demain"] => day(later(today, 2)),
        ["ce", "soir"] | ["tonight"] => Some((Some(today), Some("18:00".into()))),
        ["semaine", "prochaine"] | ["next", "week"] => day(next(today, Weekday::Monday)),
        [x, "prochain" | "prochaine"] | ["next", x] => day(weekday(x).and_then(|d| next(today, d))),
        [x] => day(weekday(x).and_then(|d| next(today, d)).or_else(|| written(x, today)))
            .or_else(|| hour(x).map(|t| (None, Some(t)))),
        ["dans" | "in", n, unit] => {
            let n: i64 = n.parse().ok().filter(|n| (0..=3650).contains(n))?;
            match *unit {
                "jour" | "jours" | "day" | "days" => day(later(today, n)),
                "semaine" | "semaines" | "week" | "weeks" => day(later(today, n * 7)),
                _ => None,
            }
        }
        _ => None,
    }
}

/// Words that make what follows part of the title: "the report of Friday".
fn binds(word: &str) -> bool {
    matches!(
        word,
        "de" | "du" | "d'" | "of" | "from" | "depuis" | "since" | "avant" | "apres" | "after" | "before" | "the"
    )
}

/// A weekday that is part of a name: "Black Friday".
fn named_day(before: &str, day: &str) -> bool {
    matches!((before, day), ("black" | "good" | "casual", "friday") | ("cyber" | "blue", "monday"))
}

/// Words that could be something else than a moment, unless announced by "at" or "on": "block 2h" is
/// a duration and "5.10" an amount or a version.
fn doubtful(word: &str) -> bool {
    let duration = word.strip_suffix('h').and_then(|h| h.parse::<u8>().ok()).is_some_and(|h| h < 7);
    let amount = word.split_once('.').is_some_and(|(d, m)| d.len() == 1 && m.len() == 2 && !m.contains('.'));
    duration || amount
}

/// Words that only announce a day or an hour, and leave with it.
fn announces(word: &str) -> bool {
    matches!(word, "a" | "at" | "le" | "la" | "pour" | "on" | "for" | "@")
}

/// Take a day or an hour off one end of the words.
fn take(words: &mut Vec<&str>, today: Date, at_end: bool) -> Option<Moment> {
    let folded: Vec<String> = words.iter().map(|w| fold(w)).collect();
    let n = folded.len();
    for len in (1..=3.min(n)).rev() {
        let (mut from, to) = if at_end { (n - len, n) } else { (0, len) };
        let Some(found) = moment(&folded[from..to], today) else { continue };
        if len == 1 {
            let alone = from == 0 || !announces(&folded[from - 1]);
            if alone && doubtful(&folded[from]) {
                continue;
            }
            if weekday(&folded[from]).is_some() {
                if at_end && from > 0 && named_day(&folded[from - 1], &folded[from]) {
                    return None;
                }
                // "Sunday brunch" is a title; "friday, call" or "friday at 9h" names the day
                let said = words[from].ends_with(',') || folded.get(to).is_some_and(|w| w == "a" || w == "at");
                if !at_end && !said {
                    return None;
                }
            }
        }
        if at_end {
            while from > 0 && announces(&folded[from - 1]) {
                from -= 1;
            }
            if from > 0 && binds(&folded[from - 1]) {
                return None;
            }
            words.truncate(from);
        } else {
            // at the start, only a clear word: "Monday review" keeps its name unless more follows
            if to < n && binds(&folded[to]) {
                return None;
            }
            words.drain(from..to);
        }
        return Some(found);
    }
    None
}

fn priority(word: &str) -> Option<u8> {
    Some(match fold(word).as_str() {
        "!1" | "!!!" | "!haute" | "!high" => 0,
        "!2" | "!!" | "!moyenne" | "!medium" => 1,
        "!3" | "!basse" | "!low" => 2,
        _ => return None,
    })
}

/// The board an `@word` names: the whole name, else the only one that starts like it.
fn named<'a>(word: &str, boards: &'a [String]) -> Option<&'a str> {
    let wanted = fold(word);
    let key = |b: &str| fold(b).replace(' ', "-");
    let exact = boards.iter().find(|b| key(b) == wanted);
    let mut starting = boards.iter().filter(|b| key(b).starts_with(&wanted));
    let only = starting.next().filter(|_| starting.next().is_none());
    exact.or(only).map(String::as_str)
}

/// Read a typed line. `boards` are the names `@` can point to.
pub fn read(text: &str, today: Date, boards: &[String]) -> Typed {
    let mut out = Typed::default();
    // a line between quotes is taken as written
    let plain = text.trim();
    if let Some(inner) = plain.strip_prefix('"').and_then(|t| t.strip_suffix('"')).filter(|t| !t.is_empty()) {
        return Typed { title: inner.to_string(), ..out };
    }
    let mut words: Vec<&str> = Vec::new();
    for word in text.split_whitespace() {
        if let Some(level) = priority(word) {
            out.priority = Some(level);
        } else if let Some(minutes) = word.strip_prefix('~').filter(|_| out.duration.is_none()).and_then(parse_duration)
        {
            out.duration = Some(minutes);
        } else if let Some(board) = word.strip_prefix('@').and_then(|w| named(w, boards)) {
            out.board = Some(board.to_string());
        } else if let Some(label) = word.strip_prefix('#').filter(|l| l.chars().any(char::is_alphabetic)) {
            out.labels.push(label.replace('_', " "));
        } else {
            words.push(word);
        }
    }
    for at_end in [true, false] {
        while !words.is_empty() {
            let mut rest = words.clone();
            let Some((day, time)) = take(&mut rest, today, at_end) else { break };
            // a second day is part of the title
            if (day.is_some() && out.day.is_some()) || (time.is_some() && out.time.is_some()) {
                break;
            }
            out.day = day.or(out.day);
            out.time = time.or(out.time.take());
            words = rest;
        }
    }
    if out.time.is_some() && out.day.is_none() {
        out.day = Some(today);
    }
    out.title = words.join(" ");
    // only a date and no title: the words were the title
    if out.title.is_empty() {
        return Typed { title: text.trim().to_string(), ..Typed::default() };
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;

    /// A Saturday.
    fn today() -> Date {
        date(2027, 1, 2)
    }

    fn typed(text: &str) -> Typed {
        read(text, today(), &["Work".to_string(), "Home works".to_string()])
    }

    #[test]
    fn days_and_hours_are_read_at_both_ends() {
        for (text, title, day, time) in [
            ("Call the office tomorrow 14h", "Call the office", Some((1, 3)), Some("14:00")),
            ("Appeler le bureau demain à 9h30", "Appeler le bureau", Some((1, 3)), Some("09:30")),
            ("demain payer la facture", "payer la facture", Some((1, 3)), None),
            ("Send it on friday", "Send it", Some((1, 8)), None),
            ("Payer pour le 12.01", "Payer", Some((1, 12)), None),
            ("Samedi prochain", "Samedi prochain", None, None),
            ("Réserver samedi prochain", "Réserver", Some((1, 9)), None),
            ("Réserver samedi", "Réserver", Some((1, 9)), None),
            ("Plan dans 3 jours", "Plan", Some((1, 5)), None),
            ("Appeler à 2h", "Appeler", Some((1, 2)), Some("02:00")),
            ("Payer le 5.01", "Payer", Some((1, 5)), None),
            ("Review in 2 weeks", "Review", Some((1, 16)), None),
            ("Bilan semaine prochaine", "Bilan", Some((1, 4)), None),
            ("Lancer la lessive ce soir", "Lancer la lessive", Some((1, 2)), Some("18:00")),
            ("Call Anna 2pm", "Call Anna", Some((1, 2)), Some("14:00")),
            ("Call Anna at 14:05", "Call Anna", Some((1, 2)), Some("14:05")),
        ] {
            let t = typed(text);
            assert_eq!(t.title, title, "{text}");
            assert_eq!(t.day, day.map(|(m, d)| date(2027, m, d)), "{text}");
            assert_eq!(t.time.as_deref(), time, "{text}");
        }
    }

    #[test]
    fn words_that_belong_to_the_title_stay() {
        for text in [
            "Relire le rapport de vendredi",
            "Notes from monday",
            "Release version 1.2",
            "Buy 3 tickets",
            "Lire le chapitre 12",
            "Bloquer 2h",
            "Préparer Black Friday",
            "Sunday brunch with Anna",
            "Plan the next week",
            "Payer Paul 5.10",
            "demain",
            "Fix bug #12",
            "Write to a@example.com",
            "Meet @nobody",
        ] {
            let t = typed(text);
            assert_eq!(t.title, text, "{text}");
            assert!(t.is_plain(), "{text}: {t:?}");
        }
    }

    #[test]
    fn board_labels_and_priority_can_be_anywhere() {
        let t = typed("!1 Ring @work the bank #urgent tomorrow");
        assert_eq!(t.title, "Ring the bank");
        assert_eq!(t.board.as_deref(), Some("Work"));
        assert_eq!(t.labels, ["urgent"]);
        assert_eq!(t.priority, Some(0));
        assert_eq!(t.day, Some(date(2027, 1, 3)));
        assert_eq!(typed("Paint @home").board.as_deref(), Some("Home works"));
        assert_eq!(typed("Paint !low").priority, Some(2));
    }

    #[test]
    fn a_duration_is_read_after_a_tilde_and_anything_doubtful_stays() {
        for (text, title, minutes) in [
            ("Write the summary ~30m", "Write the summary", 30),
            ("~2h Paint the door", "Paint the door", 120),
            ("Review ~1h30 tomorrow", "Review", 90),
        ] {
            let t = typed(text);
            assert_eq!((t.title.as_str(), t.duration), (title, Some(minutes)), "{text}");
        }
        for text in ["Buy ~30 screws", "Block 2h", "About ~ 2h", "~2h", "Wait ~soon", "Cut ~5cm"] {
            let t = typed(text);
            assert_eq!((t.title.as_str(), t.duration), (text, None), "{text}");
        }
        assert_eq!(typed("Call ~15m ~1h").title, "Call ~1h", "only the first one counts");
        assert_eq!(typed("\"Nap ~1h\"").duration, None);
    }

    #[test]
    fn a_quoted_line_is_kept_as_written() {
        let t = typed("\"Dinner tomorrow\"");
        assert_eq!(t.title, "Dinner tomorrow");
        assert!(t.is_plain());
    }

    #[test]
    fn a_day_already_past_is_next_years() {
        assert_eq!(typed("Taxes 01.01").day, Some(date(2028, 1, 1)));
        assert_eq!(typed("Taxes 31.02").title, "Taxes 31.02");
    }
}
