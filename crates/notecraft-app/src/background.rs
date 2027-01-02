//! Reminders while NøteCraft is closed (macOS, off by default): a per-user LaunchAgent runs this
//! executable every minute with [`ARG`], which reads the files, announces what is due and leaves.
//! It writes nothing in the workspace; what it announced is kept in the application's data folder,
//! where the running application looks before it rings.

use crate::i18n::{Lang, tr};
use notecraft_core::reminder_watch::{self, Ledger, Pending};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// The argument of the headless run.
pub const ARG: &str = "--check-reminders";
const LABEL: &str = "local.notecraft.app.reminders";
const EVERY_SECONDS: u32 = 60;

/// What the headless run needs to know: which folder to look at, and the language to speak.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Watch {
    pub workspace: PathBuf,
    pub lang: Lang,
}

fn watch_file(dir: &Path) -> PathBuf {
    dir.join("reminders-watch.json")
}

pub fn save_watch(dir: &Path, watch: &Watch) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let json = serde_json::to_vec(watch).map_err(std::io::Error::other)?;
    notecraft_core::fsutil::atomic_write(&watch_file(dir), &json)
}

fn load_watch(dir: &Path) -> Option<Watch> {
    serde_json::from_slice(&std::fs::read(watch_file(dir)).ok()?).ok()
}

/// The words of a notification: the title of a protected document stays private.
pub fn body(lang: Lang, title: &str, private: bool) -> String {
    match (private, title.is_empty()) {
        (true, _) => tr(lang, "reminder_private").to_string(),
        (false, true) => tr(lang, "untitled").to_string(),
        (false, false) => title.to_string(),
    }
}

/// The macOS command that shows a notification. The text is passed as data, never as script.
pub fn notification(text: &str) -> Command {
    let mut c = Command::new("/usr/bin/osascript");
    let script = "on run argv\ndisplay notification (item 1 of argv) with title \"NøteCraft\"\nend run";
    c.args(["-e", script, "--", text]).stdin(Stdio::null());
    c
}

/// What is due and not yet announced, for the folder recorded in `dir`.
fn due(dir: &Path, now: &str, today: jiff::civil::Date) -> std::io::Result<Vec<String>> {
    let Some(watch) = load_watch(dir) else { return Ok(Vec::new()) };
    let all = reminder_watch::scan(&watch.workspace)?;
    let due = Ledger::in_dir(dir).take_due(&all, now, today)?;
    Ok(due.iter().map(|p: &Pending| body(watch.lang, &p.title, p.private)).collect())
}

/// The headless run.
pub fn check() {
    let now = notecraft_core::reminder::now_local();
    match due(&notecraft_net::dirs::data_dir(), &now, jiff::ZonedDateTime::now().date()) {
        Ok(texts) => {
            for text in texts {
                if let Err(e) = notification(&text).status() {
                    notecraft_core::log::error(&format!("reminder notification: {e}"));
                }
            }
        }
        Err(e) => notecraft_core::log::warn(&format!("reminders in the background: {e}")),
    }
}

/// The LaunchAgent, as property list text.
fn plist(program: &str) -> String {
    let program = program.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>{LABEL}</string>
  <key>ProgramArguments</key>
  <array>
    <string>{program}</string>
    <string>{ARG}</string>
  </array>
  <key>StartInterval</key><integer>{EVERY_SECONDS}</integer>
  <key>RunAtLoad</key><true/>
  <key>ProcessType</key><string>Background</string>
  <key>LimitLoadToSessionType</key><string>Aqua</string>
</dict>
</plist>
"#
    )
}

/// Only an installed application is registered: not a development build, nor one opened straight
/// from a disk image, whose path will not last.
fn installable(program: &str) -> bool {
    program.contains(".app/Contents/MacOS/")
        && !program.starts_with("/Volumes/")
        && !program.contains("/AppTranslocation/")
}

fn agent_file(home: &Path) -> PathBuf {
    home.join("Library").join("LaunchAgents").join(format!("{LABEL}.plist"))
}

fn launchctl(args: &[&str]) -> bool {
    let quiet = || Stdio::null();
    Command::new("/bin/launchctl").args(args).stdout(quiet()).stderr(quiet()).status().is_ok_and(|s| s.success())
}

/// `gui/<user id>`, the launchd domain of the person's session.
fn domain() -> Option<String> {
    let out = Command::new("/usr/bin/id").arg("-u").output().ok()?;
    Some(format!("gui/{}", String::from_utf8_lossy(&out.stdout).trim().parse::<u32>().ok()?))
}

/// The path to register, or an error message key.
fn program() -> Result<String, &'static str> {
    if !cfg!(target_os = "macos") {
        return Err("remind_closed_failed");
    }
    let exe = std::env::current_exe().ok().and_then(|p| p.to_str().map(str::to_string));
    exe.filter(|p| installable(p)).ok_or("remind_closed_install_first")
}

fn load(home: &Path, program: &str) -> Result<(), &'static str> {
    let file = agent_file(home);
    let domain = domain().ok_or("remind_closed_failed")?;
    let path = file.to_str().ok_or("remind_closed_failed")?;
    let written =
        file.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| std::fs::write(&file, plist(program)));
    written.map_err(|_| "remind_closed_failed")?;
    launchctl(&["bootout", &format!("{domain}/{LABEL}")]);
    let start = || launchctl(&["bootstrap", &domain, path]);
    // launchd may need a moment after the previous one is taken out
    if start() || {
        std::thread::sleep(std::time::Duration::from_millis(500));
        start()
    } {
        return Ok(());
    }
    let _ = std::fs::remove_file(&file);
    Err("remind_closed_failed")
}

/// Switch the background reminders on. The error is the key of a message.
pub fn install(watch: &Watch) -> Result<(), &'static str> {
    let program = program()?;
    let home = std::env::home_dir().ok_or("remind_closed_failed")?;
    save_watch(&notecraft_net::dirs::data_dir(), watch).map_err(|_| "remind_closed_failed")?;
    if let Some(domain) = domain() {
        launchctl(&["enable", &format!("{domain}/{LABEL}")]);
    }
    load(&home, &program)
}

/// At start, with the option on: register again when the application has moved.
pub fn repair() {
    let (Ok(program), Some(home)) = (program(), std::env::home_dir()) else { return };
    if std::fs::read_to_string(agent_file(&home)).is_ok_and(|t| t == plist(&program)) {
        return;
    }
    if load(&home, &program).is_err() {
        notecraft_core::log::warn("the background reminders could not be registered again");
    }
}

/// Switch them off: the agent is stopped, its file and the recorded folder are removed.
pub fn remove() -> Result<(), &'static str> {
    if !cfg!(target_os = "macos") {
        return Ok(());
    }
    let home = std::env::home_dir().ok_or("remind_closed_failed")?;
    // first, so that even an agent that could not be stopped finds nothing to do
    let _ = std::fs::remove_file(watch_file(&notecraft_net::dirs::data_dir()));
    if let Some(domain) = domain() {
        launchctl(&["bootout", &format!("{domain}/{LABEL}")]);
    }
    match std::fs::remove_file(agent_file(&home)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err("remind_closed_failed"),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_agent_runs_the_headless_mode() {
        let text = plist("/Applications/A & B.app/Contents/MacOS/NoteCraft");
        assert!(text.contains("<string>/Applications/A &amp; B.app/Contents/MacOS/NoteCraft</string>"));
        assert!(text.contains(&format!("<string>{ARG}</string>")));
        assert!(text.contains("<key>StartInterval</key><integer>60</integer>"));
    }

    #[test]
    fn only_an_installed_application_is_registered() {
        assert!(installable("/Applications/NoteCraft.app/Contents/MacOS/NoteCraft"));
        assert!(!installable("/Users/a/code/target/debug/notecraft-app"));
        assert!(!installable("/Volumes/NoteCraft/NoteCraft.app/Contents/MacOS/NoteCraft"));
        assert!(!installable("/private/var/x/AppTranslocation/y/d/NoteCraft.app/Contents/MacOS/NoteCraft"));
    }

    #[test]
    fn the_headless_run_announces_once_in_the_chosen_language() {
        let dir = tempfile::tempdir().expect("temp");
        let data = dir.path().join("data");
        let root = dir.path().join("w");
        let today: jiff::civil::Date = "2027-01-02".parse().expect("a day");
        assert!(due(&data, "2027-01-02 10:00", today).expect("nothing recorded").is_empty());
        let mut ws = notecraft_core::Workspace::open_at(&root, dir.path().join("index.db")).expect("open");
        let open = ws.create_page(None, "Garden").expect("page");
        let secret = ws.create_page(None, "Safe").expect("page");
        ws.set_reminder(&open, "2027-01-02 09:00").expect("reminder");
        ws.set_reminder(&secret, "2027-01-02 09:30").expect("reminder");
        ws.set_locked(&notecraft_core::DocId::Page(secret.clone()), true).expect("lock");
        save_watch(&data, &Watch { workspace: root, lang: Lang::Fr }).expect("watch");
        let said = due(&data, "2027-01-02 10:00", today).expect("due");
        assert_eq!(said, ["Garden", tr(Lang::Fr, "reminder_private")]);
        assert!(due(&data, "2027-01-02 10:01", today).expect("due").is_empty());
    }
}
