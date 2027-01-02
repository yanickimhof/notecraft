//! The macOS calendar beside the tasks, in Today and Week: read only, kept in memory, never written
//! anywhere. The events come from a small helper of the application bundle (`macos/calendar.swift`),
//! run on a thread of its own so that the interface never waits.

use eframe::egui;
use jiff::{Timestamp, civil::Date, tz::TimeZone};
use serde::Deserialize;
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

const HELPER: &str = "notecraft-calendar";
/// Long enough for the person to answer the permission question the first time.
const TIMEOUT: Duration = Duration::from_secs(120);
/// How long an answer is shown before it is asked again.
const FRESH: Duration = Duration::from_secs(300);
const RETRY: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Event {
    pub title: String,
    pub start: i64,
    pub end: i64,
    #[serde(default)]
    pub all_day: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Problem {
    /// The person refused the access, or switched it off in the system settings.
    Denied,
    /// Not run from the installed application: there is no helper.
    Unavailable,
    Failed,
}

impl Problem {
    pub fn key(self) -> &'static str {
        match self {
            Problem::Denied => "calendar_denied",
            Problem::Unavailable => "calendar_unavailable",
            Problem::Failed => "calendar_failed",
        }
    }
}

pub type Answer = Result<Vec<Event>, Problem>;

fn read_answer(json: &[u8]) -> Answer {
    #[derive(Deserialize)]
    struct Said {
        status: String,
        #[serde(default)]
        events: Vec<Event>,
    }
    match serde_json::from_slice::<Said>(json) {
        Ok(s) if s.status == "ok" => Ok(s.events),
        Ok(s) if s.status == "denied" => Err(Problem::Denied),
        _ => Err(Problem::Failed),
    }
}

/// An event as one day shows it. No `from` and no `to`: the whole day.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub from: Option<String>,
    pub to: Option<String>,
    pub title: String,
}

/// The events of `day`: the whole-day ones first, then by hour.
pub fn on_day(events: &[Event], day: Date, zone: &TimeZone) -> Vec<Line> {
    let local = |s: i64| Timestamp::from_second(s).ok().map(|t| t.to_zoned_datetime(zone.clone()));
    let clock = |z: &jiff::ZonedDateTime| format!("{:02}:{:02}", z.hour(), z.minute());
    let mut found: Vec<(bool, i64, Line)> = events
        .iter()
        .filter_map(|e| {
            let (start, end) = (local(e.start)?, local(e.end)?);
            // an event that ends at midnight does not reach into the next day
            let last = if e.end > e.start { local(e.end - 1)? } else { start.clone() };
            if day < start.date() || day > last.date() {
                return None;
            }
            let from = (!e.all_day && start.date() == day).then(|| clock(&start));
            let to = (!e.all_day && end.date() == day).then(|| clock(&end));
            Some((from.is_some() || to.is_some(), e.start, Line { from, to, title: e.title.clone() }))
        })
        .collect();
    found.sort_by(|a, b| (a.0, a.1, &a.2.title).cmp(&(b.0, b.1, &b.2.title)));
    found.into_iter().map(|(_, _, line)| line).collect()
}

/// The helper beside the running executable, on macOS only (never there in a test run).
fn helper() -> Option<PathBuf> {
    let path = std::env::current_exe().ok()?.with_file_name(HELPER);
    (cfg!(target_os = "macos") && path.is_file()).then_some(path)
}

/// Run the helper and wait for it, but not for ever.
fn run(program: &Path, from: i64, to: i64, timeout: Duration) -> Answer {
    let mut child = Command::new(program)
        .args([from.to_string(), to.to_string()])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| Problem::Failed)?;
    let mut out = child.stdout.take().ok_or(Problem::Failed)?;
    // read while it runs: a long answer would fill the pipe and stop it
    let reader = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        out.read_to_end(&mut bytes).map(|_| bytes)
    });
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => break,
            Ok(None) if started.elapsed() < timeout => std::thread::sleep(Duration::from_millis(50)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(Problem::Failed);
            }
        }
    }
    read_answer(&reader.join().ok().and_then(Result::ok).ok_or(Problem::Failed)?)
}

/// What was read, week by week (by its Monday). Off until the person switches it on.
#[derive(Default)]
pub struct Calendar {
    pub enabled: bool,
    weeks: HashMap<Date, (Instant, Answer)>,
    pending: Option<(Date, Receiver<Answer>)>,
}

impl Calendar {
    /// Switching off forgets what was read.
    pub fn set_enabled(&mut self, on: bool) {
        if !on {
            *self = Calendar::default();
        }
        self.enabled = on;
    }

    /// The events of the week starting on `monday`; `None` while they are read for the first time.
    pub fn week(&mut self, ctx: &egui::Context, monday: Date) -> Option<Answer> {
        if !self.enabled {
            return None;
        }
        self.receive();
        let stale = self.weeks.get(&monday).is_none_or(|(at, answer)| {
            let kept = if answer.is_ok() { FRESH } else { RETRY };
            at.elapsed() >= kept
        });
        if stale && self.pending.is_none() {
            self.fetch(ctx, monday);
        }
        ctx.request_repaint_after(RETRY);
        self.weeks.get(&monday).map(|(_, answer)| answer.clone())
    }

    fn receive(&mut self) {
        let Some((monday, rx)) = &self.pending else { return };
        let answer = match rx.try_recv() {
            Ok(a) => a,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err(Problem::Failed),
        };
        self.weeks.insert(*monday, (Instant::now(), answer));
        self.pending = None;
    }

    fn fetch(&mut self, ctx: &egui::Context, monday: Date) {
        let midnight = |d: Date| d.to_zoned_datetime(TimeZone::system()).ok().map(|z| z.timestamp().as_second());
        let next = monday.checked_add(jiff::Span::new().days(7)).ok();
        let (Some(program), Some(from), Some(to)) = (helper(), midnight(monday), next.and_then(midnight)) else {
            self.weeks.insert(monday, (Instant::now(), Err(Problem::Unavailable)));
            return;
        };
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(run(&program, from, to, TIMEOUT));
            ctx.request_repaint();
        });
        self.pending = Some((monday, rx));
    }

    /// For tests: an answer put in place of one read from the system.
    #[cfg(test)]
    pub fn put(&mut self, monday: Date, answer: Answer) {
        self.enabled = true;
        self.weeks.insert(monday, (Instant::now(), answer));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> i64 {
        s.parse::<Timestamp>().expect("a time").as_second()
    }

    fn event(title: &str, start: &str, end: &str, all_day: bool) -> Event {
        Event { title: title.into(), start: at(start), end: at(end), all_day }
    }

    #[test]
    fn answers_of_the_helper_are_read() {
        let ok = br#"{"status":"ok","events":[{"title":"Lunch","start":1,"end":2,"all_day":false}]}"#;
        assert_eq!(read_answer(ok).expect("events")[0].title, "Lunch");
        assert_eq!(read_answer(br#"{"status":"denied"}"#), Err(Problem::Denied));
        assert_eq!(read_answer(b"crashed"), Err(Problem::Failed));
    }

    #[test]
    fn a_day_holds_its_events_in_order() {
        let events = [
            event("late", "2027-01-04T15:00:00Z", "2027-01-04T16:30:00Z", false),
            event("early", "2027-01-04T08:00:00Z", "2027-01-04T09:00:00Z", false),
            // three days, as EventKit gives a whole-day event: up to one second before midnight
            event("fair", "2027-01-03T00:00:00Z", "2027-01-05T23:59:59Z", true),
            event("night", "2027-01-03T22:00:00Z", "2027-01-04T00:00:00Z", false),
            event("trip", "2027-01-04T18:00:00Z", "2027-01-06T10:00:00Z", false),
        ];
        let day = |d: &str| on_day(&events, d.parse().expect("a day"), &TimeZone::UTC);
        let monday: Vec<String> = day("2027-01-04").into_iter().map(|l| l.title).collect();
        assert_eq!(monday, ["fair", "early", "late", "trip"]);
        assert_eq!(day("2027-01-03").iter().map(|l| l.title.as_str()).collect::<Vec<_>>(), ["fair", "night"]);
        let tuesday = day("2027-01-05");
        assert_eq!((tuesday[1].title.as_str(), &tuesday[1].from, &tuesday[1].to), ("trip", &None, &None));
        let wednesday = day("2027-01-06");
        assert_eq!((wednesday[0].from.as_deref(), wednesday[0].to.as_deref()), (None, Some("10:00")));
        assert!(day("2027-01-07").is_empty());
    }

    #[test]
    fn nothing_is_read_unless_switched_on_and_installed() {
        let ctx = egui::Context::default();
        let monday: Date = "2027-01-04".parse().expect("a day");
        let mut calendar = Calendar::default();
        assert_eq!(calendar.week(&ctx, monday), None);
        assert!(calendar.weeks.is_empty());
        calendar.set_enabled(true);
        // a test run has no helper beside it
        calendar.week(&ctx, monday);
        assert_eq!(calendar.week(&ctx, monday), Some(Err(Problem::Unavailable)));
        calendar.set_enabled(false);
        assert!(calendar.weeks.is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn a_helper_that_hangs_is_stopped() {
        let started = Instant::now();
        // `sleep` takes both numbers as durations
        assert_eq!(run(Path::new("sleep"), 5, 5, Duration::from_millis(100)), Err(Problem::Failed));
        assert!(started.elapsed() < Duration::from_secs(5));
    }
}
