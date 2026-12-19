#[test]
fn the_person_recording_is_not_counted_among_the_other_voices() {
    assert_eq!(other_voices(7, true), 6);
    assert_eq!(other_voices(7, false), 7);
    assert_eq!((other_voices(0, true), other_voices(1, true)), (0, 1));
}

#[test]
fn a_voice_named_while_recording_is_called_by_its_name_in_the_next_lines_only() {
    let names = vec![("Speaker 2".to_string(), "Paul".to_string())];
    let text = "[00:10] Speaker 2 : Hello everyone\n\n[00:14] Me : Hi Paul\n\n[00:20] Speaker 3 : Hello";
    let out = relabel(text, &names);
    assert_eq!(labels_in(&out), vec!["Paul", "Me", "Speaker 3"]);
    assert!(out.contains("[00:10] Paul : Hello everyone"));
    // a line that only mentions the label is left alone
    assert_eq!(relabel("[00:30] Me : Speaker 2 : is back", &names), "[00:30] Me : Speaker 2 : is back");
    assert_eq!(relabel("Speaker 2 : no time tag", &names), "Paul : no time tag");
}

#[test]
fn older_settings_files_get_the_voice_book_switched_on() {
    let p: MeetingPrefs = serde_json::from_str(r#"{"language":"fr","source":"mic"}"#).unwrap();
    assert!(p.remember_voices);
    assert_eq!(p.language, "fr");
}

#[test]
fn notes_are_never_sent_to_a_cloud_engine_without_a_click() {
    let mut p = MeetingPrefs::default();
    assert!(writes_by_itself(&p, false));
    assert!(!writes_by_itself(&p, true));
    p.auto_notes = false;
    assert!(!writes_by_itself(&p, false));
    p.auto_notes = true;
    p.notes_ai = false;
    assert!(!writes_by_itself(&p, false));
}

#[test]
fn what_is_no_longer_a_setting_goes_back_to_its_default() {
    let mut p: MeetingPrefs = serde_json::from_str(
            r#"{"rev":4,"language":"en","situation":"room","source":"mic","room_voices":true,"vad":false,"notes_ai":false,"auto_notes":false,"keep_audio":false,"remember_voices":false,"microphone":"USB","structured_notes":true}"#,
        )
        .unwrap();
    p.upgrade();
    assert_eq!((p.language.as_str(), p.situation.as_str(), p.source.as_str()), ("auto", "auto", "both"));
    assert!(!p.room_voices && p.vad);
    // what was refused stays refused
    assert!(!p.notes_ai && !p.auto_notes && !p.keep_audio);
    // what is still a choice is left alone
    assert!(!p.remember_voices);
    assert_eq!(p.microphone, "USB");
    assert_eq!(p.rev, PREFS_REV);
}

#[test]
fn a_retired_speech_model_is_replaced_once() {
    let mut p = MeetingPrefs { model: "small".into(), rev: 1, ..MeetingPrefs::default() };
    p.upgrade();
    assert!(!matches!(p.model.as_str(), "base" | "small"), "{}", p.model);
    // a later choice of the user is left alone
    let mut q = MeetingPrefs { model: "large-f16".into(), rev: 2, ..MeetingPrefs::default() };
    q.upgrade();
    assert_eq!(q.model, "large-f16");
}

use super::*;

fn b(kind: BlockKind, text: &str, depth: u8) -> Block {
    Block::new(kind, text).with_depth(depth)
}

fn transcript(lines: &[&str]) -> Vec<Block> {
    let mut v = vec![b(BlockKind::Meeting, "M", 0), b(BlockKind::Toggle { open: true }, "Transcript", 0)];
    v.extend(lines.iter().map(|l| b(BlockKind::Paragraph, l, 1)));
    v
}

#[test]
fn speakers_are_listed_in_order_and_ordinary_colons_are_not_speakers() {
    let blocks = transcript(&[
        "Speaker 1 : hello everyone",
        "Me : hi",
        "Speaker 2 : ok",
        "Speaker 1 : next point",
        "Attention : the budget changed",
        "no label at all",
    ]);
    assert_eq!(speakers(&blocks, 1), vec!["Speaker 1", "Me", "Speaker 2"]);
    // a transcript of the microphone alone, with French typography, has no speakers
    let blocks = transcript(&["Attention : le budget", "Rappel : la date", "Voici le point : suite"]);
    assert!(speakers(&blocks, 1).is_empty());
}

#[test]
fn a_name_you_typed_stays_a_speaker_once_it_opens_two_paragraphs() {
    let mut blocks = transcript(&["Speaker 1 : a", "Speaker 2 : b", "Speaker 1 : c"]);
    assert_eq!(rename_speaker(&mut blocks, 1, "Speaker 1", "Thomas Martin"), 2);
    assert_eq!(speakers(&blocks, 1), vec!["Thomas Martin", "Speaker 2"]);
    assert_eq!(rename_speaker(&mut blocks, 1, "Thomas Martin", "Thomas"), 2, "it can be renamed again");
}

#[test]
fn renaming_changes_only_that_speaker_and_keeps_the_text_untouched() {
    let mut blocks = transcript(&["Speaker 1 : a : b", "Speaker 2 : Speaker 1 said so", "Speaker 1 : c"]);
    assert_eq!(rename_speaker(&mut blocks, 1, "Speaker 1", "Anna"), 2);
    let texts: Vec<&str> = blocks[2..].iter().map(|x| x.text.as_str()).collect();
    assert_eq!(texts, vec!["Anna : a : b", "Speaker 2 : Speaker 1 said so", "Anna : c"]);
}

#[test]
fn renaming_to_an_existing_name_merges_two_speakers() {
    let mut blocks = transcript(&["Speaker 1 : a", "Speaker 2 : b", "Speaker 3 : c"]);
    assert_eq!(rename_speaker(&mut blocks, 1, "Speaker 3", "Speaker 1"), 1);
    assert_eq!(speakers(&blocks, 1), vec!["Speaker 1", "Speaker 2"]);
}

#[test]
fn doubtful_lines_are_marked_in_the_person_s_language() {
    let notes = "## Décisions\n- Budget de 40 k (?)\n- On livre vendredi\n";
    assert_eq!(
        uncertain_marks(notes, "incertain"),
        "## Décisions\n- Budget de 40 k (incertain)\n- On livre vendredi\n"
    );
    assert_eq!(uncertain_marks(notes, "?"), notes);
}

#[test]
fn the_room_is_told_from_the_last_half_minute_not_from_the_start() {
    let w = |mic: f32, system: f32| Levels { at: 0.0, mic, system };
    assert_eq!(room_heard(&[]), None);
    assert_eq!(room_heard(&[w(0.05, 0.0), w(0.05, 0.0)]), None, "too early");
    assert_eq!(room_heard(&[w(0.05, 0.0), w(0.05, 0.0), w(0.05, 0.0)]), Some(true));
    assert_eq!(room_heard(&[w(0.005, 0.0), w(0.005, 0.0), w(0.005, 0.0)]), None, "nobody speaks");
    assert_eq!(room_heard(&[w(0.05, 0.0), w(0.05, 0.0), w(0.05, 0.01)]), Some(false), "the Mac plays");
    // a call that played at the start and stopped is seen too (the old peak-based check never saw it)
    assert_eq!(room_heard(&[w(0.05, 0.3), w(0.05, 0.0), w(0.05, 0.0), w(0.05, 0.0)]), Some(true));
}

#[test]
fn a_time_in_front_of_a_line_does_not_hide_the_speaker() {
    let mut blocks = transcript(&["[00:05] Speaker 1 : a", "[00:09] Speaker 2 : b", "[01:02] Speaker 1 : c"]);
    assert_eq!(speakers(&blocks, 1), vec!["Speaker 1", "Speaker 2"]);
    assert_eq!(rename_speaker(&mut blocks, 1, "Speaker 1", "Anna"), 2);
    let texts: Vec<&str> = blocks[2..].iter().map(|b| b.text.as_str()).collect();
    assert_eq!(texts, vec!["[00:05] Anna : a", "[00:09] Speaker 2 : b", "[01:02] Anna : c"]);
}

#[test]
fn bad_names_and_other_transcripts_are_left_alone() {
    let mut blocks = transcript(&["Speaker 1 : a"]);
    for bad in ["", "   ", "a : b", "line\nbreak", "one two three four five", &"x".repeat(40), "Speaker 1"] {
        assert_eq!(rename_speaker(&mut blocks, 1, "Speaker 1", bad), 0, "{bad:?}");
    }
    assert_eq!(blocks[2].text, "Speaker 1 : a");
    // another meeting's transcript, after the next meeting block, is out of reach
    let mut two = transcript(&["Speaker 1 : a"]);
    two.push(b(BlockKind::Paragraph, "Speaker 1 : outside", 0));
    assert_eq!(rename_speaker(&mut two, 1, "Speaker 1", "Z"), 1);
    assert_eq!(two[3].text, "Speaker 1 : outside");
}

#[test]
fn finds_the_transcript_and_the_notes() {
    let blocks = vec![
        b(BlockKind::Paragraph, "intro", 0),
        b(BlockKind::Meeting, "Weekly", 0),
        b(BlockKind::Heading(2), "Summary", 0),
        b(BlockKind::Paragraph, "We ship.", 0),
        b(BlockKind::Toggle { open: false }, "Transcript", 0),
        b(BlockKind::Paragraph, "hello there", 1),
        b(BlockKind::Paragraph, "after", 0),
    ];
    let l = locate(&blocks, 1);
    assert_eq!(l.transcript, Some(4));
    assert_eq!(l.notes, 2..4);
    assert_eq!(transcript_text(&blocks, 4), "hello there");
}

#[test]
fn a_meeting_without_transcript_has_no_notes_range() {
    let blocks = vec![b(BlockKind::Meeting, "", 0), b(BlockKind::Paragraph, "x", 0)];
    let l = locate(&blocks, 0);
    assert_eq!(l.transcript, None);
    assert!(l.notes.is_empty());
}

#[test]
fn does_not_borrow_the_transcript_of_the_next_meeting() {
    let blocks = vec![
        b(BlockKind::Meeting, "A", 0),
        b(BlockKind::Meeting, "B", 0),
        b(BlockKind::Toggle { open: false }, "Transcript", 0),
    ];
    assert_eq!(locate(&blocks, 0).transcript, None);
    assert_eq!(locate(&blocks, 1).transcript, Some(2));
}

#[test]
fn transcript_title_in_both_languages() {
    assert!(is_transcript_title("Transcript"));
    assert!(is_transcript_title(" transcription "));
    assert!(!is_transcript_title("Notes"));
}
