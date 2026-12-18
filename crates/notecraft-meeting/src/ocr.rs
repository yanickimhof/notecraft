//! Reads the names of the participants from a screenshot (a call window, an invitation), on this Mac:
//! the text is recognised by the system's own Vision framework, nothing leaves the machine.

use std::path::Path;

/// Words of call and calendar windows that are never a person.
const NOT_NAMES: &[&str] = &[
    "mute",
    "unmute",
    "camera",
    "share",
    "chat",
    "leave",
    "participants",
    "people",
    "meeting",
    "call",
    "join",
    "invite",
    "host",
    "guest",
    "you",
    "me",
    "organizer",
    "organiser",
    "attendees",
    "microphone",
    "reactions",
    "more",
    "apps",
    "activities",
    "activity",
    "activité",
    "chat",
    "chát",
    "calendar",
    "calls",
    "files",
    "search",
    "share",
    "leave",
    "closed",
    "rooms",
    "room",
    "manage",
    "assign",
    "preview",
    "microsoft",
    "breakout",
    "record",
    "recording",
    "settings",
    "view",
    "raise",
    "hand",
    "teams",
    "zoom",
    "meet",
    "notes",
    "participant",
    "participants",
    "présentateur",
    "organisateur",
    "invités",
    "participants",
    "vous",
    "moi",
    "micro",
    "partager",
    "quitter",
    "réunion",
    "appel",
    "plus",
    "enregistrement",
    "paramètres",
];

/// The answer to an invitation, or the role in it, written next to a name in Teams or Outlook. It is removed,
/// and the name beside it is kept.
const STATUSES: &[&str] = &[
    "accepted",
    "declined",
    "tentative",
    "required",
    "optional",
    "unknown",
    "pending",
    "resource",
    "ressource",
    "accepté",
    "acceptée",
    "refusé",
    "refusée",
    "provisoire",
    "obligatoire",
    "facultatif",
    "facultative",
];

/// The names found in the lines of text of a screenshot: one to four words made of letters, not a word of the
/// interface, with the marks "(you)", "(host)" or "- Guest" removed, each name once.
pub fn names_in(lines: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for raw in lines {
        // a line of three or more comma separated items is a list of people ("Serena, Aadi, Ray, +16")
        let parts: Vec<&str> = raw.split(',').collect();
        let items: Vec<&str> = if parts.len() >= 3 { parts } else { vec![raw.as_str()] };
        for item in items {
            if let Some(name) = candidate(item) {
                if !out.iter().any(|n| n.eq_ignore_ascii_case(&name)) {
                    out.push(name);
                }
            }
        }
    }
    out
}

/// One name out of one piece of text, or nothing when it is not a person.
fn candidate(raw: &str) -> Option<String> {
    // a piece may hold the name followed by a role in brackets or after a dash
    let mut line = raw.split(['(', '[', '\u{2013}', '\u{2014}', '|', ',']).next().unwrap_or("").trim().to_string();
    if let Some((head, _)) = line.split_once(" - ") {
        line = head.trim().to_string();
    }
    let mut words: Vec<&str> =
        line.split_whitespace().filter(|w| !STATUSES.contains(&w.to_lowercase().as_str())).collect();
    let line = words.join(" ");
    // a microphone or status icon is often read as a lone character after the name
    while words.len() > 1 && words.last().is_some_and(|w| w.chars().count() <= 1) {
        words.pop();
    }
    if words.is_empty() || words.len() > 4 {
        return None;
    }
    let letters = |w: &&str| w.chars().all(|c| c.is_alphabetic() || c == '\'' || c == '-' || c == '.');
    if !words.iter().all(letters) || !words.iter().any(|w| w.chars().count() >= 2) {
        return None;
    }
    if words.iter().any(|w| NOT_NAMES.contains(&w.to_lowercase().trim_matches('.').to_string().as_str())) {
        return None;
    }
    // text cut short by the screenshot ("Mig...", "Andre.") is not a whole name
    if line.contains("..") || words.iter().any(|w| w.ends_with('.') && w.chars().count() > 4) {
        return None;
    }
    // a name starts with a capital letter
    if !words.iter().all(|w| w.chars().next().is_some_and(char::is_uppercase)) {
        return None;
    }
    let name = words.join(" ");
    // initials such as the avatar of a room are not a person
    if words.len() == 1 && (name.chars().count() < 3 || name.chars().all(char::is_uppercase)) {
        return None;
    }
    Some(name)
}

/// The lines of text of an image file, recognised by the system (empty when it cannot be read).
/// Names are read without language correction, which would "fix" them.
pub fn read_lines(path: &Path) -> Vec<String> {
    recognise(path, false)
}

/// The text of a picture or a screenshot, with the system's language correction on.
pub fn read_text(path: &Path) -> Vec<String> {
    recognise(path, true)
}

#[cfg(target_os = "macos")]
fn recognise(path: &Path, correct: bool) -> Vec<String> {
    use objc2::rc::autoreleasepool;
    use objc2::AnyThread;
    use objc2_foundation::{NSDictionary, NSString, NSURL};
    use objc2_vision::VNImageRequestHandler;

    let Some(p) = path.to_str() else { return Vec::new() };
    // SAFETY: plain Vision calls on objects created here, with a file URL and no callbacks.
    autoreleasepool(|_| unsafe {
        let url = NSURL::fileURLWithPath(&NSString::from_str(p));
        let handler =
            VNImageRequestHandler::initWithURL_options(VNImageRequestHandler::alloc(), &url, &NSDictionary::new());
        run_request(&handler, correct)
    })
}

/// Run the text recognition of Vision on an image already handed to `handler`.
#[cfg(target_os = "macos")]
fn run_request(handler: &objc2_vision::VNImageRequestHandler, correct: bool) -> Vec<String> {
    use objc2_foundation::NSArray;
    use objc2_vision::{VNRecognizeTextRequest, VNRequest, VNRequestTextRecognitionLevel};
    {
        let request = VNRecognizeTextRequest::new();
        request.setRecognitionLevel(VNRequestTextRecognitionLevel::Accurate);
        request.setUsesLanguageCorrection(correct);
        let as_request: &VNRequest = &request;
        if let Err(e) = handler.performRequests_error(&NSArray::from_slice(&[as_request])) {
            eprintln!("ocr error: {e:?}");
            return Vec::new();
        }
        let mut lines = Vec::new();
        if let Some(results) = request.results() {
            for obs in results.iter() {
                if let Some(top) = obs.topCandidates(1).iter().next() {
                    lines.push(top.string().to_string());
                }
            }
        }
        lines
    }
}

#[cfg(target_os = "macos")]
#[link(name = "PDFKit", kind = "framework")]
extern "C" {}
#[cfg(target_os = "macos")]
#[link(name = "AppKit", kind = "framework")]
extern "C" {}

/// A size and a rectangle as PDFKit sends them (two and four doubles).
#[cfg(target_os = "macos")]
#[repr(C)]
#[derive(Clone, Copy)]
struct Size {
    width: f64,
    height: f64,
}
#[cfg(target_os = "macos")]
#[repr(C)]
#[derive(Clone, Copy)]
struct Point {
    x: f64,
    y: f64,
}
#[cfg(target_os = "macos")]
#[repr(C)]
#[derive(Clone, Copy)]
struct Rect {
    origin: Point,
    size: Size,
}
#[cfg(target_os = "macos")]
// SAFETY: the same layout and encoding as CGSize and CGRect.
unsafe impl objc2::Encode for Size {
    const ENCODING: objc2::Encoding = objc2::Encoding::Struct("CGSize", &[f64::ENCODING, f64::ENCODING]);
}
#[cfg(target_os = "macos")]
// SAFETY: the same layout and encoding as CGPoint.
unsafe impl objc2::Encode for Point {
    const ENCODING: objc2::Encoding = objc2::Encoding::Struct("CGPoint", &[f64::ENCODING, f64::ENCODING]);
}
#[cfg(target_os = "macos")]
// SAFETY: the same layout and encoding as CGRect.
unsafe impl objc2::Encode for Rect {
    const ENCODING: objc2::Encoding = objc2::Encoding::Struct("CGRect", &[Point::ENCODING, Size::ENCODING]);
}

/// Most pages read from one document.
pub const MAX_PDF_PAGES: usize = 100;

/// The text of a PDF, page by page: the text layer when the page has one, otherwise the page is drawn and
/// read like a picture. A locked PDF gives nothing. Everything happens on this Mac.
#[cfg(target_os = "macos")]
pub fn read_pdf(path: &Path) -> Vec<String> {
    use objc2::rc::{autoreleasepool, Retained};
    use objc2::runtime::{AnyClass, AnyObject};
    use objc2::{msg_send, AnyThread};
    use objc2_foundation::{NSData, NSDictionary, NSString, NSURL};
    use objc2_vision::VNImageRequestHandler;

    let Some(p) = path.to_str() else { return Vec::new() };
    let Some(class) = AnyClass::get(c"PDFDocument") else { return Vec::new() };
    // SAFETY: PDFKit and AppKit messages on objects created here; every pointer is checked for null before use,
    // and the autorelease pool owns what PDFKit hands back.
    autoreleasepool(|_| unsafe {
        let url = NSURL::fileURLWithPath(&NSString::from_str(p));
        let raw: *mut AnyObject = msg_send![class, alloc];
        let raw: *mut AnyObject = msg_send![raw, initWithURL: &*url];
        let Some(doc) = Retained::from_raw(raw) else { return Vec::new() };
        let locked: bool = msg_send![&*doc, isLocked];
        if locked {
            return Vec::new();
        }
        let pages: usize = msg_send![&*doc, pageCount];
        let mut lines = Vec::new();
        for i in 0..pages.min(MAX_PDF_PAGES) {
            let page: *mut AnyObject = msg_send![&*doc, pageAtIndex: i];
            if page.is_null() {
                continue;
            }
            let text: *mut NSString = msg_send![page, string];
            let layer = if text.is_null() { String::new() } else { (*text).to_string() };
            if !layer.trim().is_empty() {
                lines.extend(layer.lines().map(str::to_string));
                continue;
            }
            // a scanned page: draw it twice as large as its box (at most 3000 points) and read it
            let bounds: Rect = msg_send![page, boundsForBox: 0isize];
            let scale = (2.0f64).min(3000.0 / bounds.size.width.max(bounds.size.height).max(1.0));
            let size = Size { width: bounds.size.width * scale, height: bounds.size.height * scale };
            let image: *mut AnyObject = msg_send![page, thumbnailOfSize: size, forBox: 0isize];
            if image.is_null() {
                continue;
            }
            let tiff: *mut NSData = msg_send![image, TIFFRepresentation];
            if tiff.is_null() {
                continue;
            }
            let handler = VNImageRequestHandler::initWithData_options(
                VNImageRequestHandler::alloc(),
                &*tiff,
                &NSDictionary::new(),
            );
            lines.extend(run_request(&handler, true));
        }
        lines
    })
}

#[cfg(not(target_os = "macos"))]
pub fn read_pdf(_path: &Path) -> Vec<String> {
    Vec::new()
}

/// The text of a picture or of a PDF, chosen by the file's extension.
pub fn read_document(path: &Path) -> Vec<String> {
    if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf")) {
        read_pdf(path)
    } else {
        read_text(path)
    }
}

#[cfg(not(target_os = "macos"))]
fn recognise(_path: &Path, _correct: bool) -> Vec<String> {
    Vec::new()
}

/// The names of the people on a screenshot.
pub fn read_names(path: &Path) -> Vec<String> {
    names_in(&read_lines(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(l: &[&str]) -> Vec<String> {
        l.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn people_are_kept_and_the_interface_is_not() {
        let found = names_in(&v(&[
            "Julie Martin (Host)",
            "Marc",
            "Mute",
            "Paul Durand - Guest",
            "Participants (4)",
            "12:30",
            "Nina, Acme",
            "Serena, Aadi, Ray, +16",
            "Lynne Robbins L",
            "share screen now please",
            "Marc",
            "Luc-Henri Roy (you)",
        ]));
        assert_eq!(
            found,
            vec![
                "Julie Martin",
                "Marc",
                "Paul Durand",
                "Nina",
                "Serena",
                "Aadi",
                "Ray",
                "Lynne Robbins",
                "Luc-Henri Roy"
            ]
        );
    }

    #[test]
    fn the_answer_to_an_invitation_is_not_a_person() {
        let found = names_in(&v(&[
            "Accepted",
            "Declined",
            "Julie Martin Accepted",
            "Tentative",
            "Marc",
            "Provisoire",
            "Resource",
        ]));
        assert_eq!(found, vec!["Julie Martin", "Marc"]);
    }

    /// Run by hand on a screenshot: `NC_OCR_IMG=/path.png cargo test -p notecraft-meeting ocr_image -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn ocr_image() {
        let Ok(p) = std::env::var("NC_OCR_IMG") else { return };
        let lines = read_lines(std::path::Path::new(&p));
        println!("LINES {lines:?}");
        println!("NAMES {:?}", names_in(&lines));
    }
}
