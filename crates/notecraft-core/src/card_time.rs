//! How often a card comes back: what is written in a card's file and how it is read back.

/// What a repeat counts in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unit {
    Day,
    /// Monday to Friday.
    Weekday,
    Week,
    Month,
}

/// A repeat as a card stores it: `daily`, `weekdays`, `weekly`, `monthly`, or `3d`, `2w`, `6m` for
/// every so many days, weeks or months; `after:` in front counts from the day of completion.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Repeat {
    pub every: u16,
    pub unit: Unit,
    pub after: bool,
}

impl Repeat {
    pub fn parse(text: &str) -> Option<Repeat> {
        let (after, body) = match text.strip_prefix("after:") {
            Some(rest) => (true, rest),
            None => (false, text),
        };
        let (every, unit) = match body {
            "daily" => (1, Unit::Day),
            "weekdays" => (1, Unit::Weekday),
            "weekly" => (1, Unit::Week),
            "monthly" => (1, Unit::Month),
            _ => {
                let (count, unit) = [('d', Unit::Day), ('w', Unit::Week), ('m', Unit::Month)]
                    .into_iter()
                    .find_map(|(letter, unit)| body.strip_suffix(letter).map(|n| (n, unit)))?;
                if count.is_empty() || !count.bytes().all(|b| b.is_ascii_digit()) {
                    return None;
                }
                (count.parse().ok().filter(|n| (1..=999).contains(n))?, unit)
            }
        };
        Some(Repeat { every, unit, after })
    }

    /// The shortest way to write it; one day, week or month keeps the names older versions know.
    pub fn stored(self) -> String {
        let body = match (self.every, self.unit) {
            (_, Unit::Weekday) => "weekdays".to_string(),
            (1, Unit::Day) => "daily".to_string(),
            (1, Unit::Week) => "weekly".to_string(),
            (1, Unit::Month) => "monthly".to_string(),
            (n, Unit::Day) => format!("{n}d"),
            (n, Unit::Week) => format!("{n}w"),
            (n, Unit::Month) => format!("{n}m"),
        };
        if self.after { format!("after:{body}") } else { body }
    }

    /// The same day one step later. `wanted` is the day of the month a rhythm in months aims at.
    pub fn step(self, day: jiff::civil::Date, wanted: u8) -> Option<jiff::civil::Date> {
        use jiff::civil::Weekday::{Friday, Saturday};
        let every = i64::from(self.every);
        let span = match self.unit {
            Unit::Day => jiff::Span::new().try_days(every),
            Unit::Weekday => jiff::Span::new().try_days(match day.weekday() {
                Friday => 3,
                Saturday => 2,
                _ => 1,
            }),
            Unit::Week => jiff::Span::new().try_weeks(every),
            Unit::Month => jiff::Span::new().try_months(every),
        };
        let next = day.checked_add(span.ok()?).ok()?;
        if self.unit != Unit::Month {
            return Some(next);
        }
        let d = i8::try_from(wanted).unwrap_or(31).clamp(1, next.days_in_month());
        jiff::civil::Date::new(next.year(), next.month(), d).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;

    #[test]
    fn repeats_are_read_and_written() {
        for text in ["daily", "weekdays", "weekly", "monthly", "3d", "2w", "6m", "after:daily", "after:10d"] {
            assert_eq!(Repeat::parse(text).unwrap().stored(), text);
        }
        assert_eq!(Repeat::parse("1w").unwrap().stored(), "weekly");
        for text in ["", "yearly", "0d", "1000d", "d", "-2w", "2y", "after:", "é"] {
            assert_eq!(Repeat::parse(text), None, "{text}");
        }
    }

    #[test]
    fn steps_keep_weekdays_and_month_ends() {
        let step = |rule: &str, from, wanted| Repeat::parse(rule).unwrap().step(from, wanted);
        // 1 January 2027 is a Friday
        assert_eq!(step("weekdays", date(2027, 1, 1), 0), Some(date(2027, 1, 4)));
        assert_eq!(step("weekdays", date(2027, 1, 2), 0), Some(date(2027, 1, 4)));
        assert_eq!(step("weekdays", date(2027, 1, 3), 0), Some(date(2027, 1, 4)));
        assert_eq!(step("weekdays", date(2027, 1, 4), 0), Some(date(2027, 1, 5)));
        assert_eq!(step("2w", date(2027, 1, 4), 0), Some(date(2027, 1, 18)));
        assert_eq!(step("3d", date(2027, 1, 30), 0), Some(date(2027, 2, 2)));
        assert_eq!(step("2m", date(2026, 12, 31), 31), Some(date(2027, 2, 28)));
        assert_eq!(step("2m", date(2027, 2, 28), 31), Some(date(2027, 4, 30)));
    }
}
