#[test]
fn the_notes_list_everyone_invited_not_only_the_voices_named() {
    let notes = "# Participants\n- Yann Donon\n\nSummary";
    let invited = vec!["Dominique Pichon".to_string(), "Yann Donon".to_string(), "Yanick Imhof".to_string()];
    let out = list_the_invited(notes, &invited);
    assert_eq!(out, "# Participants\n- Dominique Pichon\n- Yann Donon\n- Yanick Imhof\n\nSummary");
    let inline = list_the_invited("Participants: Julie", &["Marc".to_string(), "Julie".to_string()]);
    assert_eq!(inline, "Participants: Marc, Julie");
    assert_eq!(list_the_invited("Participants: Julie", &[]), "Participants: Julie");
}

#[test]
fn an_outlook_list_loses_its_roles_and_rooms_and_turns_names_around() {
    let page = "Participants: Pichon, Dominique <d.pichon@acme.test>; Required; Makuch, Ludovic; Resource; CH CR 123 - VC; Donon, Yann; Optional; Imhof, Yanick";
    assert_eq!(participants_in(page), vec!["Dominique Pichon", "Ludovic Makuch", "Yann Donon", "Yanick Imhof"]);
    // a list already cut by commas keeps its names, without the labels
    assert_eq!(participants_in("Participants: Julie, Required, Marc, Optional"), vec!["Julie", "Marc"]);
}

use super::*;
use std::cell::RefCell;

fn transcript() -> String {
    let mut t = String::new();
    for i in 0..400 {
        t.push_str(&format!("Alice : Point {i}: we discuss the budget of 41,500 for Lyon and the plan for Geneva.\n"));
        t.push_str(&format!("Bob : Ok I will send the offer on 4 Dec, number {i}.\n"));
    }
    t
}

#[test]
fn fillers_and_repeats_are_cleaned() {
    let t = "Alice : Mm\nAlice : We ship Friday.\nAlice : And test Monday.\nBob : ok\nBob : Fine with that.";
    assert_eq!(clean_segments(t), vec!["Alice : We ship Friday. And test Monday.", "Bob : Fine with that."]);
}

#[test]
fn one_label_for_everything_still_gives_small_turns() {
    let line = |i: usize| format!("Me : sentence number {i} says something rather ordinary about the plan.");
    let t: Vec<String> = (0..300).map(line).collect();
    let segs = clean_segments(&t.join("\n"));
    assert!(segs.len() > 20, "{}", segs.len());
    assert!(segs.iter().all(|s| s.chars().count() < 1100));
    let parts = split_parts(&segs, PART_CHARS, PART_OVERLAP);
    assert!(parts.len() >= 3);
    // a single very long line is cut too
    let long = format!("Me : {}", "word. ".repeat(1000));
    assert!(clean_segments(&long).len() > 4);
}

#[test]
fn real_names_are_kept_as_speakers() {
    let segs = clean_segments(
        "Me : hello there friend\nSpeaker 3 : a long answer here\nAlice : yes of course\nAlice : more words",
    );
    assert_eq!(speaker_names(&segs), vec!["Alice".to_string()]);
}

#[test]
fn parts_overlap_and_cover_everything() {
    let segs: Vec<String> = (0..100).map(|i| format!("A : sentence number {i} with some more words in it")).collect();
    let parts = split_parts(&segs, 800, 200);
    assert!(parts.len() > 3);
    assert!(parts[0].contains("number 0 "));
    assert!(parts.last().unwrap().contains("number 99 "));
    // the end of one part opens the next
    let last_line = parts[0].lines().last().unwrap();
    assert!(parts[1].contains(last_line));
}

#[test]
fn extracts_are_parsed_and_checked() {
    let part = "Alice : the budget is 41,500 for Lyon and we go with Lyon\nBob : I will send it";
    let raw = "Sure!\n- DECISION: go with Lyon | \"we go with Lyon\"\nACTION: Bob | send the offer | 4 Dec | \"I will send it\"\nACTION: Carol | review | - | \"Carol will review it\"\nFACT: Lyon | budget of 99,000\nFACT: Lyon | budget of 41,500\nDECISION: invented | \"nobody ever said this\"\nDECISION: no quote at all\nrandom commentary\nNONE";
    let e = parse_extracts(raw, part);
    assert_eq!(e.len(), 7);
    assert_eq!((e[0].kind.clone(), e[0].text.as_str()), (Kind::Decision, "go with Lyon"));
    assert_eq!((e[1].kind.clone(), e[1].text.as_str()), (Kind::Action, "Bob | send the offer | 4 Dec"));
    assert_eq!(e[2].kind, Kind::Fact, "an action nobody can be quoted on is only a fact");
    assert!(e[3].text.ends_with("(?)"), "number not in the part is marked");
    assert!(!e[4].text.ends_with("(?)"));
    assert_eq!(e[5].kind, Kind::Fact);
    assert_eq!(e[6].kind, Kind::Fact);
}

#[test]
fn numbers_are_compared_without_separators() {
    assert!(numbers_in("41,500 and 41 500").contains(&"41500".to_string()));
    let src = number_set("the sum is 41,500 euros");
    assert!(!unsupported_numbers("a budget of 41 500", &src));
    assert!(unsupported_numbers("a budget of 48 000", &src));
    // small numbers are often spoken as words
    assert!(!unsupported_numbers("2 engineers", &src));
}

#[test]
fn invented_names_and_figures_are_marked() {
    let transcript = "Alice : we use the shared drive. The budget is 41,500.";
    let notes = "# Notes\n- We use Dropbox for files\n- Budget of 41 500\n- Budget of 52 000\n- Alice sends the file";
    let (out, n) = flag_unsupported(notes, transcript, "");
    assert_eq!(n, 2, "{out}");
    assert!(out.contains("Dropbox (?)") || out.contains("for files (?)"));
    assert!(out.contains("52 000 (?)") || out.contains("52 000\n") || out.contains("(?)"));
    assert!(!out.contains("Budget of 41 500 (?)"));
    assert!(!out.contains("Alice sends the file (?)"));
}

#[test]
fn a_section_that_only_copies_the_template_is_dropped() {
    let tpl = "## Next meeting\nDate or timing, only if mentioned.\n";
    let notes = "## Summary\n- We ship Friday.\n\n## Next meeting\n- Date or timing, only if mentioned.";
    assert_eq!(drop_echoed_sections(notes, tpl), "## Summary\n- We ship Friday.");
    let real = "## Next meeting\n- Friday at 10";
    assert_eq!(drop_echoed_sections(real, tpl), real);
}

#[test]
fn the_attendees_are_read_from_the_page() {
    let page = "Date: 10.12\nParticipants: Julie, Luc (à distance), Marc et Paul\nPrésentation du projet: Falcon";
    assert_eq!(participants_in(page), vec!["Julie", "Luc", "Marc", "Paul"]);
    let bullets = "## Participants\n- Julie (en salle)\n- Marc\n\nAgenda";
    assert_eq!(participants_in(bullets), vec!["Julie", "Marc"]);
    assert!(participants_in("Agenda: budget").is_empty());
}

#[test]
fn participants_must_be_people_of_the_meeting() {
    let speakers = vec!["Alice".to_string()];
    let notes = "# T\n\n## Participants:\n- Alice\n- Excel\n- GPS\n\n## TL;DR\nx";
    let out = clean_participants(notes, &speakers, "Attendees: Bob Martin");
    assert!(out.contains("- Alice") && !out.contains("Excel") && !out.contains("GPS"), "{out}");
    assert!(out.contains("## TL;DR"));
    // nobody known: the line goes
    let none = clean_participants("Participants: Gira, Chat\n\nText", &[], "");
    assert_eq!(none.trim(), "Text");
    // inline list
    let inline = clean_participants("Participants: Alice, Bob Martin, Excel", &speakers, "Bob Martin was there");
    assert_eq!(inline, "Participants: Alice, Bob Martin");
}

#[test]
fn titles_and_the_meeting_date_are_not_flagged() {
    let notes = "# Plan\n12 Mar 2026 09:30\n\n**Demonstrations and Partnerships**\n- We ship Friday";
    let (out, n) = flag_unsupported(notes, "Alice : we ship Friday", "12 Mar 2026 09:30");
    assert_eq!(n, 0, "{out}");
}

#[test]
fn the_template_decides_about_times_language_and_title() {
    // no times unless the template asks for them
    let plain = NotesRequest {
        structure: "# Compte rendu\n## Résumé\n## Décisions\n## Actions",
        title: "T",
        date: "d",
        transcript: "x",
        page_notes: "",
        vocabulary: "",
        voices: "",
        detailed: true,
    };
    let p = single_pass_prompt(&plain, "[00:05] Alice : bonjour", &[]);
    assert!(p.system.contains("never write a time"), "{}", p.system);
    assert!(!p.system.contains("for example [12:31]"));
    assert!(p.user.contains("# Compte rendu"), "the template's title line is kept");
    assert!(p.user.contains("the template is in French"), "{}", p.user);
    assert!(!p.user.contains("the language the transcript is spoken in"));
    let timed = NotesRequest { structure: "## Decisions, each with its [mm:ss] timestamp", ..plain };
    assert!(structure_wants_times(timed.structure));
    let p = single_pass_prompt(&timed, "[00:05] Alice : hello", &[]);
    assert!(p.system.contains("for example [12:31]"));
    assert!(!p.user.contains("the template is in French"));
    assert!(!structure_wants_times("## Summary\n## Decisions"));
    // the built-in templates ask for none
    for k in NOTE_TEMPLATES_FOR_TEST {
        assert!(!structure_wants_times(crate::note_structure_text(k)), "{k}");
    }
}

const NOTE_TEMPLATES_FOR_TEST: &[&str] =
    &["summary", "minutes", "actions", "one_on_one", "interview", "lecture", "sales"];

#[test]
fn times_are_removed_from_notes_that_must_not_have_any() {
    assert_eq!(strip_times("- Bob sends the offer [12:31]."), "- Bob sends the offer.");
    assert_eq!(strip_times("[1:02:03] Start\n- [ ] Task [00:05]"), "Start\n- [ ] Task");
    assert_eq!(strip_times("See [[Page]] and [note]"), "See [[Page]] and [note]");
    assert_eq!(
        template_sections("Write notes with: ## Summary (3 lines), ## Decisions, ## Action items."),
        "Summary; Decisions; Action items"
    );
}

#[test]
fn a_prompt_of_the_final_step_holds_the_template_and_no_house_limits() {
    let req = NotesRequest {
        structure: "## Context\n## Risks\n## Next steps",
        title: "T",
        date: "d",
        transcript: "x",
        page_notes: "",
        vocabulary: "",
        voices: "",
        detailed: true,
    };
    let p = write_prompt(&req, "Purpose: x", &[], &[], &[], "");
    assert!(!p.system.contains("two minutes") && !p.system.contains("at most 6 topics"));
    assert!(!p.system.contains("is left out"));
    assert!(p.user.contains("## Risks"));
}

#[test]
fn spellings_of_the_template_reach_every_step() {
    let tpl = "- Glossary: prefer these spellings: Atlantis, Falcon\n- Known recognition errors (heard → correct): Orian → Orion\n- Write short notes";
    let g = glossary_lines(tpl);
    assert!(g.contains("Atlantis") && g.contains("Orion") && !g.contains("short notes"));
    assert!(glossary_lines("## Summary").is_empty());
}

#[test]
fn the_users_vocabulary_reaches_every_step() {
    let req = NotesRequest {
        structure: "## Summary",
        title: "T",
        date: "d",
        transcript: "x",
        page_notes: "",
        vocabulary: "Atlantis,\nSCION",
        voices: "",
        detailed: true,
    };
    assert_eq!(all_glossary(&req), "Names and terms spelled this way: Atlantis, SCION");
    let p = single_pass_prompt(&req, "Alice : hello", &[]);
    assert!(p.user.contains("Atlantis, SCION"));
}

#[test]
fn times_follow_a_turn_from_the_transcript_to_the_notes() {
    let t = "[00:05] Alice : we ship the report on Friday
[00:09] Alice : agreed
[12:31] Bob : I will send the budget to Carol tomorrow
[12:40] Bob : thanks";
    assert_eq!(split_time("[12:31] Bob : hi"), (Some("[12:31]"), "Bob : hi"));
    assert_eq!(split_time("[note] Bob : hi").0, None);
    assert_eq!(split_speaker("[12:31] Bob : hi"), (Some("Bob"), "hi"));
    let segs = clean_segments(t);
    assert_eq!(segs[0], "[00:05] Alice : we ship the report on Friday agreed");
    assert!(segs[1].starts_with("[12:31] Bob : I will send"));
    assert_eq!(speaker_names(&segs), vec!["Alice", "Bob"]);
    let part = segs.join(
        "
",
    );
    let raw = "ACTION: Bob | send the budget to Carol | tomorrow | \"I will send the budget to Carol tomorrow\"
FACT: report | the report ships on Friday";
    let items = parse_extracts(raw, &part);
    assert_eq!(items[0].kind, Kind::Action);
    assert_eq!(items[0].time.as_deref(), Some("[12:31]"));
    assert_eq!(items[1].time.as_deref(), Some("[00:05]"));
    let shown = render_extracts(&items);
    assert!(shown.contains("- [12:31] Bob | send the budget"), "{shown}");
    // a fact keeps no time in the extracts
    assert!(shown.contains("- report | the report ships on Friday"), "{shown}");
    // an old transcript without times still works
    let old = clean_segments(
        "Alice : hello there
Alice : second part",
    );
    assert_eq!(old, vec!["Alice : hello there second part"]);
}

#[test]
fn a_long_part_that_comes_back_empty_is_asked_about_again() {
    use std::cell::Cell;
    let line = "Alice : the new pipeline keeps every raw file and the cleaned version is rebuilt from the latest raw one each week";
    let transcript = std::iter::repeat_n(line, 200).collect::<Vec<_>>().join("\n");
    let asked_again = Cell::new(0);
    let llm = |p: &Prompt| -> Result<String, AiError> {
        if p.system.contains("list what it contains") {
            if p.user.contains("This part is not empty") {
                asked_again.set(asked_again.get() + 1);
                Ok("FACT: pipeline | every raw file is kept and the cleaned version is rebuilt each week".into())
            } else {
                Ok("NONE".into())
            }
        } else if p.system.contains("one stretch of a meeting") {
            Ok("- every raw file is kept and the cleaned version is rebuilt each week".into())
        } else if p.system.contains("You write meeting notes") {
            assert!(p.user.contains("every raw file is kept"), "the facts reach the writing step");
            Ok("## Summary\n- raw files are kept".into())
        } else {
            Ok("Purpose: a pipeline".into())
        }
    };
    let req = NotesRequest {
        structure: "## Summary",
        title: "T",
        date: "d",
        transcript: &transcript,
        page_notes: "",
        vocabulary: "",
        voices: "",
        detailed: true,
    };
    let out = write_notes(&llm, &req, &Progress::default()).unwrap();
    assert!(asked_again.get() >= 2, "every empty part was asked again");
    assert!(out.markdown.contains("raw files are kept"));
}

#[test]
fn only_the_first_questions_are_kept() {
    let items: Vec<Extract> =
        (0..30).map(|i| Extract { kind: Kind::Question, text: format!("question {i}"), time: None, part: 0 }).collect();
    assert_eq!(thin(items, 100_000).len(), MAX_QUESTIONS);
}

#[test]
fn lists_are_tidied() {
    let notes = "## Decisions\n- [ ] None explicitly stated.\n\n## Actions\n- [ ] Bob | send the offer | 4 Dec\n- [ ] Speaker 6 | review it | -\n\n## Summary\n- [x] kept as a bullet\n\n## Next meeting\nNone mentioned.";
    let out = tidy_lists(notes);
    assert!(!out.contains("Decisions") && !out.contains("Next meeting"), "{out}");
    let explicit =
        tidy_lists("## Decisions\n- No explicit decisions were made in the transcript.\n\n## Summary\n- kept");
    assert!(!explicit.contains("Decisions") && explicit.contains("kept"), "{explicit}");
    assert!(out.contains("- [ ] send the offer (Bob, 4 Dec)"), "{out}");
    assert!(out.contains("- [ ] review it (TBD, TBD)"), "{out}");
    assert!(out.contains("- kept as a bullet") && !out.contains("[x]"), "{out}");
}

#[test]
fn words_of_the_template_are_allowed() {
    let (out, n) = flag_unsupported("- Le projet Atlantis avance", "nothing about it", "Glossary: Atlantis");
    assert_eq!(n, 0, "{out}");
}

#[test]
fn duplicates_are_dropped_and_facts_thinned() {
    let a = Extract { kind: Kind::Fact, text: "Lyon | budget of 41,500 for the survey".into(), time: None, part: 0 };
    let b =
        Extract { kind: Kind::Fact, text: "Lyon | the budget of 41,500 for the survey".into(), time: None, part: 0 };
    assert_eq!(dedupe(vec![a.clone(), b]).len(), 1);
    let many: Vec<Extract> = (0..100)
        .map(|i| Extract {
            kind: Kind::Fact,
            text: format!("fact number {i} {}", "x".repeat(100)),
            time: None,
            part: 0,
        })
        .collect();
    let mut with_decision = many.clone();
    with_decision.push(Extract { kind: Kind::Decision, text: "keep me".into(), time: None, part: 0 });
    let thinned = thin(with_decision, 4000);
    assert!(thinned.iter().any(|e| e.text == "keep me"));
    assert!(thinned.len() < 60);
}

#[test]
fn a_long_transcript_is_read_part_by_part() {
    let calls = RefCell::new(Vec::<String>::new());
    let llm = |p: &Prompt| -> Result<String, AiError> {
        calls.borrow_mut().push(p.system.clone());
        if p.system.contains("prepare the writer") {
            Ok("Purpose: plan\nMain subjects: budget".into())
        } else if p.system.contains("list what it contains") {
            Ok("FACT: Lyon | budget of 41,500\nACTION: Bob | send the offer | 4 Dec | \"I will send the offer on 4 Dec\"".into())
        } else if p.system.contains("one stretch of a meeting") {
            Ok("- Budget of 41 500 for Lyon".into())
        } else {
            assert!(p.user.contains("<extracts>"));
            assert!(p.user.contains("STRETCH BY STRETCH"), "the facts reach the final step stretch by stretch");
            assert!(p.user.contains("Bob | send the offer | 4 Dec"));
            assert!(!p.user.contains("Point 17:"), "the final prompt carries extracts, not the transcript");
            Ok("# Notes\n- Budget of 41 500 for Lyon\n- Bob sends the offer".into())
        }
    };
    let req = NotesRequest {
        structure: "## Summary",
        title: "Plan",
        date: "12 Mar 2026",
        transcript: &transcript(),
        page_notes: "",
        vocabulary: "",
        voices: "",
        detailed: true,
    };
    let progress = Progress::default();
    let out = write_notes(&llm, &req, &progress).unwrap();
    assert!(out.parts > 3);
    let blocks = out.parts.div_ceil(BLOCK_PARTS);
    // every part repeats the same facts, so only the first stretch keeps any: one summary call
    assert_eq!(calls.borrow().len(), out.parts + 1 + 2);
    assert_eq!(out.flagged, 0, "{}", out.markdown);
    assert!(out.markdown.contains("<summary>Detailed notes by stretch</summary>"), "{}", out.markdown);
    assert!(
        out.markdown.contains("**Part 1 of") && out.markdown.contains("- Budget of 41 500 for Lyon"),
        "{}",
        out.markdown
    );
    assert_eq!(progress.label().unwrap(), format!("{0}/{0}", out.parts + blocks + 2));
}

#[test]
fn the_subject_of_the_meeting_comes_from_all_of_it() {
    let words = ["prototype", "markers", "hiring", "staffing", "planning", "cables", "session", "tablet"];
    let mut t = String::new();
    for w in words {
        for i in 0..75 {
            t.push_str(&format!("Alice : we talk about {w} now, remark {i}, and it takes a while to go through.\n"));
        }
    }
    let prompts = RefCell::new(Vec::<(String, String)>::new());
    let llm = |p: &Prompt| -> Result<String, AiError> {
        prompts.borrow_mut().push((p.system.clone(), p.user.clone()));
        if p.system.contains("list what it contains") {
            let found: Vec<String> = words
                .iter()
                .filter(|w| p.user.split("<part>").nth(1).is_some_and(|t| t.contains(&format!("about {w} now"))))
                .map(|w| format!("FACT: {w} | the team went through {w}"))
                .collect();
            Ok(found.join("\n"))
        } else if p.system.contains("prepare the writer") {
            Ok("Main subjects: WHOLE-MEETING".into())
        } else if p.system.contains("one stretch of a meeting") {
            Ok("- a stretch".into())
        } else {
            Ok("## Summary\n- notes".into())
        }
    };
    let req = NotesRequest {
        structure: "## Summary",
        title: "T",
        date: "d",
        transcript: &t,
        page_notes: "",
        vocabulary: "",
        voices: "",
        detailed: false,
    };
    write_notes(&llm, &req, &Progress::default()).unwrap();
    let prompts = prompts.borrow();
    let at = prompts.iter().position(|(s, _)| s.contains("prepare the writer")).unwrap();
    let last_read = prompts.iter().rposition(|(s, _)| s.contains("list what it contains")).unwrap();
    assert!(at > last_read, "the subject is asked for once every part has been read");
    for w in words {
        assert!(prompts[at].1.contains(w), "{w} is missing from what the subject is made of");
    }
    assert!(prompts[..at].iter().all(|(_, u)| !u.contains("WHOLE-MEETING")));
    let after: Vec<_> = prompts[at + 1..]
        .iter()
        .filter(|(s, _)| s.contains("one stretch of a meeting") || s.contains("You write meeting notes"))
        .collect();
    assert!(!after.is_empty() && after.iter().all(|(_, u)| u.contains("WHOLE-MEETING")));
}

#[test]
fn every_part_has_its_share_of_the_overview() {
    let items: Vec<Extract> = (0..600)
        .map(|i| Extract {
            kind: Kind::Fact,
            text: format!("part{} fact {i} {}", i / 50, "x".repeat(150)),
            time: None,
            part: i / 50,
        })
        .collect();
    let o = overview(&items, 12, 9000);
    assert!((0..12).all(|p| o.contains(&format!("part{p} fact"))));
    assert!(o.chars().count() < 10_500, "{}", o.chars().count());
}

#[test]
fn a_long_meeting_that_fits_is_read_in_one_call_and_falls_back_to_parts() {
    let t = transcript();
    let req = NotesRequest {
        structure: "## Summary",
        title: "Plan",
        date: "12 Mar 2026",
        transcript: &t,
        page_notes: "",
        vocabulary: "",
        voices: "",
        detailed: true,
    };
    let calls = RefCell::new(0);
    let llm = |p: &Prompt| -> Result<String, AiError> {
        *calls.borrow_mut() += 1;
        assert!(p.user.contains("Point 0:") && p.user.contains("Point 399:"), "the whole meeting, start to end");
        Ok("## Summary\n- Budget of 41,500 for Lyon".into())
    };
    let out = write_notes_with(&llm, &req, &Progress::default(), LOCAL_SINGLE_PASS_CHARS).unwrap();
    assert_eq!((*calls.borrow(), out.parts), (1, 1));

    let llm = |p: &Prompt| -> Result<String, AiError> {
        if p.user.contains("<transcript>") {
            Err(AiError::Timeout)
        } else if p.system.contains("list what it contains") {
            Ok("FACT: Lyon | budget of 41,500".into())
        } else {
            Ok("- Budget of 41,500 for Lyon".into())
        }
    };
    let out = write_notes_with(&llm, &req, &Progress::default(), LOCAL_SINGLE_PASS_CHARS).unwrap();
    assert!(out.parts > 1);
    assert!(out.warnings.iter().any(|w| w.contains("could not be read in one go")), "{:?}", out.warnings);
}

#[test]
fn a_french_meeting_gets_french_notes_whatever_the_template() {
    let fr = "Alice : on fait la démo avec les données pour le client et la suite est dans le plan.";
    let rule = notes_language_rule("## Decisions, ## Actions, ## Summary of the meeting", fr);
    assert!(rule.contains("held in French"), "{rule}");
    let rule = notes_language_rule("## Summary", "Alice : the plan is ready for the client and this is next.");
    assert!(!rule.contains("French"), "{rule}");
}

#[test]
fn an_owner_nobody_named_is_removed() {
    let t = "[02:42] Speaker 1 : Julie, you are in the meeting.\n[19:01] Speaker 1 : it is just a wording.\n[28:46] Speaker 1 : I have the file, I will take a first look.";
    let line = "- [ ] Julie \u{2014} 17 Dec \u{2014} Review the file [28:46]";
    assert_eq!(ground_owners(line, t), "- [ ] Unassigned \u{2014} 17 Dec \u{2014} Review the file [28:46]");
    let named = "[28:40] Speaker 2 : Julie, can you review the file?";
    assert_eq!(ground_owners(line, named), line);
    let mine = "[28:46] Me : I have the file, I will take a first look.";
    assert_eq!(ground_owners(line, mine), line);
}

#[test]
fn the_word_action_is_not_an_owner() {
    let t = "[53:37] Speaker 1 : the platform needs an API.\n[41:20] Speaker 1 : Julie is working on the models.";
    assert_eq!(
        ground_owners("- [ ] Action \u{2014} Paul \u{2014} Clarify the API [53:37]", t),
        "- [ ] Unassigned \u{2014} Clarify the API [53:37]"
    );
    assert_eq!(
        ground_owners("- [ ] Action \u{2014} Julie \u{2014} Choose the models [41:20]", t),
        "- [ ] Julie \u{2014} Choose the models [41:20]"
    );
}

#[test]
fn a_short_transcript_is_read_in_one_go() {
    let calls = RefCell::new(0);
    let llm = |_: &Prompt| -> Result<String, AiError> {
        *calls.borrow_mut() += 1;
        Ok("- We ship Friday".into())
    };
    let req = NotesRequest {
        structure: "## Summary",
        title: "T",
        date: "d",
        transcript: "Alice : we ship Friday.",
        page_notes: "",
        vocabulary: "",
        voices: "",
        detailed: true,
    };
    let out = write_notes(&llm, &req, &Progress::default()).unwrap();
    assert_eq!((out.parts, *calls.borrow()), (1, 1));
}

#[test]
fn times_that_no_line_of_the_transcript_is_near_are_marked() {
    assert_eq!(times_in("a [12:31] b [1:02:03] c [x:1] [123:4]"), vec![751, 3723]);
    let transcript = "[00:00] Me : bonjour\n[12:20] Speaker 1 : on valide\n";
    let notes = "## Décisions\n- On valide [12:31]\n- Budget voté [45:00]\n- Sans heure\n";
    let (out, n) = flag_times(notes, transcript);
    assert_eq!(n, 1);
    assert!(out.contains("On valide [12:31]\n") && out.contains("Budget voté [45:00] (?)"), "{out}");
    assert_eq!(flag_times(notes, "no times here").1, 0);
}

#[test]
fn times_are_looked_up_again_from_the_words_of_each_bullet() {
    let t = "[00:10] Speaker 1 : on parle du budget de la maison
[05:20] Speaker 2 : quand j'ai terminé de travailler sur les filtres
[05:27] Speaker 2 : il faudrait faire un point avec Yannick
[12:02] Speaker 1 : la livraison du prototype est prévue en janvier";
    let notes = "- [ ] Faire un point avec Yannick après les filtres [26:23]
- Livraison du prototype en janvier [26:23]
- Sans rapport du tout [03:00]
- Sans heure
";
    let out = fix_times(notes, t);
    assert!(out.contains("après les filtres [05:20]"), "{out}");
    assert!(out.contains("Livraison du prototype en janvier [12:02]"), "{out}");
    assert!(out.contains("Sans rapport du tout [03:00]"), "a bullet that matches nothing keeps its time: {out}");
    assert!(out.ends_with("- Sans heure\n"));
    assert_eq!(fix_times(notes, "no times here"), notes);
}

#[test]
fn a_joke_is_not_a_decision_and_a_scrap_is_not_a_question() {
    let part = "[29:23] Speaker 4 : Il y a pas les photos de vacances qui passent ?
[29:36] Speaker 4 : Qu'est-ce qu'on ne ferait pas, on devrait l'inventer.
[30:00] Speaker 4 : On part sur un workshop fin janvier.
[30:10] Speaker 3 : Je vais relancer Antoine demain.
[30:20] Speaker 3 : Antoine a écrit un mail hier.";
    let raw = "DECISION: inventer un sujet | \"on devrait l'inventer\"
DECISION: workshop fin janvier | \"On part sur un workshop fin janvier\"
ACTION: Speaker 3 | relancer Antoine | demain | \"Je vais relancer Antoine demain\"
ACTION: Speaker 3 | écrire à Antoine | - | \"Antoine a écrit un mail hier\"
QUESTION: Est-ce qu'on arrive à streamliner le processus dans... | -
QUESTION: Qui prépare le workshop de fin janvier avec Paul ? | Speaker 4";
    let kinds: Vec<Kind> = parse_extracts(raw, part).into_iter().map(|e| e.kind).collect();
    assert_eq!(kinds, vec![Kind::Fact, Kind::Decision, Kind::Action, Kind::Fact, Kind::Question]);
}

#[test]
fn noise_voices_lose_their_label_and_called_names_replace_speaker_numbers() {
    let t = "[00:00] Me : bonjour tout le monde
[00:05] Speaker 3 : Nina, c'est à toi pour les icônes et les filtres de la carte
[00:08] Speaker 2 : je travaille sur les icônes cette semaine et je regarde les filtres de la carte avec le client
[00:20] Speaker 5 : euh
[00:25] Speaker 3 : très bien, on continue avec le budget de l'équipe pour l'année prochaine
[00:40] Speaker 3 : Nina, tu as d'autres points sur les prototypes ?
[00:45] Speaker 2 : non c'est tout pour moi, je vous envoie les maquettes avant la fin de la semaine";
    let out = tidy_speakers(t, "Nina, Hugo, Acme");
    assert!(out.contains("[00:08] Nina : je travaille"), "{out}");
    assert!(out.contains("[00:20] euh"), "{out}");
    assert!(!out.contains("Speaker 5") && !out.contains("Speaker 2"), "{out}");
    assert!(out.contains("Me : bonjour") && out.contains("Speaker 3 : très bien"), "{out}");
    // without the name in the vocabulary, or called only once, nothing is renamed
    assert!(tidy_speakers(t, "Hugo").contains("Speaker 2 : je travaille"));
    let once = t.replace(
        "[00:40] Speaker 3 : Nina, tu as d'autres points sur les prototypes ?",
        "[00:40] Speaker 3 : tu as d'autres points sur les prototypes ?",
    );
    assert!(tidy_speakers(&once, "Nina").contains("Speaker 2 : je travaille"));
}

#[test]
fn the_summary_of_every_stretch_follows_the_notes() {
    let stretches = vec![
        ("[00:00] to [12:31]".to_string(), "- budget de 41 500".to_string()),
        ("[12:40] to [29:45]".to_string(), "- livraison en janvier".to_string()),
    ];
    let titles: Vec<String> = (0..2).map(|i| stretch_title(&stretches[i].0, i + 1, 2, true, true)).collect();
    assert_eq!(titles[0], "[00:00] à [12:31]");
    let out = with_detailed_notes("## Résumé\n- ok\n", &stretches, &titles, true);
    assert!(
        out.starts_with("## Résumé\n- ok\n\n<details>\n<summary>Notes détaillées par tranche</summary>\n"),
        "{out}"
    );
    assert!(out.contains("**[12:40] à [29:45]**\n\n- livraison en janvier"), "{out}");
    // a template without times gets the number of the part, not the times
    assert_eq!(stretch_title("[00:00] to [12:31]", 1, 3, false, false), "Part 1 of 3");
    assert_eq!(stretch_title("stretch 2 of 3", 2, 3, true, true), "Partie 2 sur 3");
    assert_eq!(with_detailed_notes("x", &[], &[], false), "x");
}
#[test]
fn voices_are_matched_to_the_participants_and_the_unsure_ones_stay_marked() {
    let people = vec!["Julie".to_string(), "Marc Roux".to_string(), "Paul".to_string()];
    let v = parse_identification(
            "Speaker 2 = Marc | high\nSpeaker 3 = Paul | low\nSpeaker 4 = Marc | medium\nSpeaker 5 = Bob | high\nSpeaker 6 = ? | low",
            &people,
        );
    assert_eq!(
        v,
        vec![
            Voice { label: "Speaker 2".into(), name: "Marc Roux".into(), sure: true },
            Voice { label: "Speaker 3".into(), name: "Paul".into(), sure: false },
        ]
    );
    let t = "[00:01] Speaker 2 : bonjour\n[00:05] Speaker 3 : salut\n[00:09] Me : ok\n";
    let named = apply_voices(t, &v);
    assert!(named.contains("Marc Roux : bonjour"));
    assert!(named.contains("Speaker 3 (?) : salut"));
    assert!(named.contains("Me : ok"));
    let line = voices_line(&v);
    assert_eq!(line, "Voix : Speaker 2 = Marc Roux ; Speaker 3 = Paul (?)");
    // the person corrects the line: it is read back as it is
    let fixed = line.replace("Paul (?)", "Paul").replace("Speaker 2 = Marc Roux", "Speaker 2 = Julie");
    let back = parse_voices(&fixed, &people);
    assert_eq!(back[0].name, "Julie");
    assert!(back[1].sure);
    assert!(has_generic_voices(t));
    assert!(!has_generic_voices(&named.replace("Speaker 3 (?)", "Zed")));
}

#[test]
fn the_model_is_asked_only_when_the_page_names_participants_and_never_again_once_corrected() {
    use std::cell::Cell;
    let calls = Cell::new(0);
    let llm = |p: &Prompt| -> Result<String, AiError> {
        if p.system.contains("match the anonymous voices") {
            calls.set(calls.get() + 1);
            return Ok("Speaker 2 = Marc | high".into());
        }
        Ok("- Marc a parlé du budget".into())
    };
    let t = "[00:01] Speaker 2 : Marc ici, le budget est de 40\n[00:09] Me : très bien\n";
    let mut req = NotesRequest {
        structure: "## Summary",
        title: "Sync",
        date: "2026-12-10",
        transcript: t,
        page_notes: "Participants: Julie, Marc",
        vocabulary: "",
        voices: "",
        detailed: true,
    };
    let out = write_notes(&llm, &req, &Progress::default()).unwrap();
    assert_eq!(calls.get(), 1);
    assert_eq!(out.voices, "Voix : Speaker 2 = Marc");
    req.voices = "Voix : Speaker 2 = Julie";
    let out = write_notes(&llm, &req, &Progress::default()).unwrap();
    assert_eq!(calls.get(), 1, "a corrected line is used as it is");
    assert_eq!(out.voices, "Voix : Speaker 2 = Julie");
    req.page_notes = "";
    req.voices = "";
    let out = write_notes(&llm, &req, &Progress::default()).unwrap();
    assert_eq!(calls.get(), 1, "no participants, no question");
    assert!(out.voices.is_empty());
}
#[test]
fn the_stretch_pass_speaks_the_language_of_the_template_and_uses_one_form() {
    let facts =
        vec![Extract { kind: Kind::Fact, text: "Budget | 40 000 CHF".into(), time: Some("[12:31]".into()), part: 0 }];
    let fr = block_prompt("", "", "[00:00] to [12:31]", &facts, "## Résumé\nLes décisions prises", "");
    assert!(fr.system.contains("template is in French"));
    assert!(fr.system.contains("- [mm:ss] Subject:"));
    assert!(fr.user.contains("- [12:31] Budget | 40 000 CHF"));
    let en = block_prompt("", "", "x", &facts, "## Summary\nThe decisions", "");
    assert!(en.system.contains("in the language the transcript is spoken in"));
}

#[test]
fn a_stretch_the_notes_say_nothing_about_is_found_and_asked_again() {
    let stretches = vec![
        ("[00:00] to [12:00]".to_string(), "- [03:00] Budget: the budget of Lyon is 41500 francs".to_string()),
        (
            "[12:00] to [24:00]".to_string(),
            "- [15:00] Migration: the migration of the gateway starts in March".to_string(),
        ),
    ];
    assert_eq!(uncovered_stretches("The budget of Lyon is 41500 francs.", &stretches), vec![1]);
    assert!(uncovered_stretches("Budget Lyon 41500; gateway migration starts March", &stretches).is_empty());
    let md = with_detailed_notes("## Summary\n- x", &stretches, &["A".into(), "B".into()], false);
    assert!(md.contains("<details>\n<summary>Detailed notes by stretch</summary>"));
    assert!(md.trim_end().ends_with("</details>"));
}
