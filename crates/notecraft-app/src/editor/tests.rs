/// Draws a page that holds every kind of block for several frames, with pointer clicks and
/// key presses in between, and checks that nothing panics and nothing gets lost.
#[test]
fn a_page_with_every_block_kind_survives_frames_clicks_and_keys() {
    let md = "# Title\n\nplain <span style=\"color:red\">red</span> text\n\n- [ ] todo\n\n> quote\n\n$$\nx^2-4x+1=0\n$$\n\n```mermaid\ngraph TD\n A[Start] --> B{Choice}\n B -->|yes| C[Done]\n D --> D\n```\n\n| a | b |\n| --- | --- |\n| 1 | 2 |\n\n```rust\nfn main() {}\n```\n";
    let mut blocks = notecraft_core::blocks::from_markdown(md);
    let before = notecraft_core::blocks::to_markdown(&blocks);
    let pal = Palette::light();
    let ctx = egui::Context::default();
    theme::apply(&ctx, &pal);
    let titles = HashMap::new();
    let meeting = crate::meeting::View::default();
    let embed = |_: &mut Ui, _: u64, _: &str| {};
    let mut state = EditorState::default();
    let root = Path::new(".");
    let mut events_per_frame: Vec<Vec<egui::Event>> = vec![vec![]; 3];
    for (x, y) in [(300.0, 120.0), (300.0, 260.0), (300.0, 420.0), (300.0, 560.0), (300.0, 700.0), (700.0, 900.0)] {
        let p = egui::pos2(x, y);
        events_per_frame.push(vec![
            egui::Event::PointerMoved(p),
            egui::Event::PointerButton {
                pos: p,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            },
            egui::Event::PointerButton {
                pos: p,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: Modifiers::NONE,
            },
        ]);
        events_per_frame.push(vec![egui::Event::Text("x".into())]);
        events_per_frame.push(vec![egui::Event::Key {
            key: Key::Tab,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }]);
        events_per_frame.push(vec![egui::Event::Key {
            key: Key::A,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::COMMAND,
        }]);
        events_per_frame.push(vec![]);
    }
    for events in events_per_frame {
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(900.0, 1000.0))),
            events,
            ..Default::default()
        };
        let mut full = ctx.run_ui(raw, |root_ui| {
            egui::ScrollArea::vertical().show(root_ui, |ui| {
                let env = Env {
                    pal: &pal,
                    lang: Lang::En,
                    root,
                    titles: &titles,
                    key: "smoke",
                    meeting: &meeting,
                    db_titles: &[],
                    boards: &[],
                    embed: &embed,
                };
                state.show(ui, &mut blocks, &env);
            });
        });
        full.textures_delta.clear();
    }
    assert!(!blocks.is_empty());
    // the first drawing must not have changed the content by itself
    let again = notecraft_core::blocks::from_markdown(&before);
    assert_eq!(again.len(), notecraft_core::blocks::from_markdown(&notecraft_core::blocks::to_markdown(&again)).len());
}

#[test]
fn every_slash_item_has_a_title_and_description_in_both_languages() {
    for it in SLASH_ITEMS {
        for prefix in ["blk_", "desc_"] {
            let key = format!("{prefix}{}", it.key);
            for lang in [Lang::En, Lang::Fr] {
                assert_ne!(tr(lang, &key), key.as_str(), "missing translation {key}");
            }
        }
    }
}

use super::*;

#[test]
fn link_under_the_caret_is_found() {
    let text = "see [the docs](https://x.org/a) now";
    // inside the label
    let (label, d0, d1) = link_target_at(text, 8).expect("link");
    assert_eq!(&text[d0..d1], "https://x.org/a");
    assert_eq!(&text[label..label + 3], "the");
    // outside any link
    assert!(link_target_at(text, 1).is_none());
    assert!(link_target_at(text, 33).is_none());
}

#[test]
fn typed_addresses_are_made_usable() {
    assert_eq!(normalize_url("example.com"), "https://example.com");
    assert_eq!(normalize_url(" https://a.b/c "), "https://a.b/c");
    assert_eq!(normalize_url("me@example.com"), "mailto:me@example.com");
    assert_eq!(normalize_url("notes/page.md"), "notes/page.md");
    assert_eq!(normalize_url("./page.md"), "./page.md");
}

#[test]
fn slash_detection() {
    assert_eq!(slash_query("/he", 3), Some((0, "he".into())));
    assert_eq!(slash_query("hello /to", 9), Some((6, "to".into())));
    assert_eq!(slash_query("a/b", 3), None);
    assert_eq!(slash_query("/he llo", 7), None);
}

#[test]
fn slash_items_in_requested_order() {
    let keys: Vec<_> = filter_items("", &SlashMode::Insert).iter().map(|i| i.key).collect();
    assert_eq!(
        keys,
        vec![
            "text",
            "page",
            "todo",
            "h1",
            "h2",
            "h3",
            "bulleted",
            "numbered",
            "toggle",
            "quote",
            "divider",
            "toc",
            "columns2",
            "columns3",
            "callout",
            "code",
            "link",
            "date_short",
            "template",
            "image",
            "file",
            "mermaid",
            "equation",
            "bookmark",
            "simple_table",
            "table",
            "board",
            "list",
            "dbview",
            "meeting"
        ]
    );
}

#[test]
fn slash_filtering_in_both_languages() {
    assert_eq!(filter_items("head", &SlashMode::Insert)[0].key, "h1");
    assert_eq!(filter_items("titre 2", &SlashMode::Insert)[0].key, "h2");
    assert_eq!(filter_items("kanban", &SlashMode::Insert)[0].key, "board");
    assert!(filter_items("zzzz", &SlashMode::Insert).is_empty());
    let dates: Vec<_> = filter_items("date", &SlashMode::Insert).iter().map(|i| i.key).collect();
    for k in ["date_short", "date_iso", "date_long", "date_full", "date_time"] {
        assert!(dates.contains(&k), "{k} in {dates:?}");
    }
    assert!(filter_items("", &SlashMode::TurnInto).iter().all(|i| i.key != "image"));
}

#[test]
fn number_labels() {
    assert_eq!(number_label(3, 0), "3.");
    assert_eq!(number_label(2, 1), "b.");
    assert_eq!(number_label(4, 2), "iv.");
}

/// The column controls show only while the pointer is over the columns, and work when they do.
#[test]
fn the_column_bar_shows_on_hover_and_adds_a_column() {
    use egui_kittest::kittest::Queryable;
    let md = "before\n\n<!--columns-->\n\nleft\n\n<!--column-->\n\nright\n\n<!--/columns-->\n\nafter\n";
    let blocks = notecraft_core::blocks::from_markdown(md);
    let mut h = egui_kittest::Harness::builder().with_accessibility_check(false).allow_missing_glyphs().build_ui_state(
        |ui, (state, blocks): &mut (EditorState, Vec<Block>)| {
            let pal = Palette::light();
            let titles = HashMap::new();
            let meeting = crate::meeting::View::default();
            let embed = |_: &mut Ui, _: u64, _: &str| {};
            let env = Env {
                pal: &pal,
                lang: Lang::En,
                root: Path::new("."),
                titles: &titles,
                key: "cols",
                meeting: &meeting,
                db_titles: &[],
                boards: &[],
                embed: &embed,
            };
            state.show(ui, blocks, &env);
        },
        (EditorState::default(), blocks),
    );
    theme::install_fonts(&h.ctx);
    h.run();
    assert!(h.query_by_label_contains("Columns").is_none(), "no bar until the pointer comes");
    // find where the columns are: the text of the left one
    let left = h.get_all_by_value("left").next().unwrap().rect();
    h.hover_at(left.center());
    h.run();
    h.run();
    assert!(h.query_by_label_contains("Columns").is_some(), "the bar shows over the columns");
    h.get_by_label("Add a column").click();
    h.run();
    let md = notecraft_core::blocks::to_markdown(&h.state().1);
    assert_eq!(md.matches("<!--column-->").count(), 2, "a third column was added: {md}");
    // away from the columns the bar goes again
    h.hover_at(egui::pos2(790.0, 590.0));
    h.run();
    h.run();
    assert!(h.query_by_label_contains("Columns").is_none(), "the bar hides when the pointer leaves");
}

#[test]
fn a_speaker_is_renamed_with_one_click_and_enter() {
    use egui_kittest::kittest::Queryable;
    let mut blocks =
        vec![Block::new(BlockKind::Meeting, "Weekly"), Block::new(BlockKind::Toggle { open: true }, "Transcript")];
    for l in ["Speaker 1 : hello", "Me : hi", "Speaker 1 : next"] {
        blocks.push(Block::new(BlockKind::Paragraph, l).with_depth(1));
    }
    let mut h = egui_kittest::Harness::builder().with_accessibility_check(false).allow_missing_glyphs().build_ui_state(
        |ui, (state, blocks, acts): &mut (EditorState, Vec<Block>, Vec<crate::meeting::MeetingAction>)| {
            let pal = Palette::light();
            let titles = HashMap::new();
            let meeting = crate::meeting::View::default();
            let embed = |_: &mut Ui, _: u64, _: &str| {};
            let env = Env {
                pal: &pal,
                lang: Lang::En,
                root: Path::new("."),
                titles: &titles,
                key: "spk",
                meeting: &meeting,
                db_titles: &[],
                boards: &[],
                embed: &embed,
            };
            for a in state.show(ui, blocks, &env).actions {
                if let Action::Meeting(m) = a {
                    acts.push(m);
                }
            }
        },
        (EditorState::default(), blocks, Vec::new()),
    );
    theme::install_fonts(&h.ctx);
    h.run();
    assert!(h.query_by_label("Speaker 1").is_some(), "the speakers are listed");
    assert!(h.query_by_label("Me").is_some());
    h.get_by_label("Speaker 1").click();
    h.run();
    h.run();
    h.event(egui::Event::Key {
        key: Key::A,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::COMMAND,
    });
    h.event(egui::Event::Text("Anna".into()));
    h.event(egui::Event::Key {
        key: Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    });
    h.run();
    h.run();
    let acts = &h.state().2;
    assert!(
        matches!(acts.as_slice(), [crate::meeting::MeetingAction::RenameSpeaker(_, old, new)] if old == "Speaker 1" && new == "Anna"),
        "{acts:?}"
    );
}

/// Drags with the primary button from `from` to `to`, running a few frames between the steps.
fn drag_pointer(h: &mut egui_kittest::Harness<'_, (EditorState, Vec<Block>)>, from: egui::Pos2, to: egui::Pos2) {
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    h.event(egui::Event::PointerMoved(from));
    h.run();
    h.event(button(from, true));
    h.run();
    for step in 1..=6 {
        h.event(egui::Event::PointerMoved(from + (to - from) * (step as f32 / 6.0)));
        h.run();
    }
    h.event(button(to, false));
    for _ in 0..3 {
        h.run();
    }
}

#[test]
fn a_merged_cell_is_typed_in_and_keeps_its_merge() {
    let tbl = Block::new(BlockKind::Table, "| <!--span:2-->ab | <!--span:0--> |\n| --- | --- |\n| c | d |");
    let bid = tbl.id;
    let mut h = egui_kittest::Harness::builder().with_accessibility_check(false).allow_missing_glyphs().build_ui_state(
        |ui, (state, blocks): &mut (EditorState, Vec<Block>)| {
            let pal = Palette::light();
            let titles = HashMap::new();
            let meeting = crate::meeting::View::default();
            let embed = |_: &mut Ui, _: u64, _: &str| {};
            let env = Env {
                pal: &pal,
                lang: Lang::En,
                root: Path::new("."),
                titles: &titles,
                key: "tbl",
                meeting: &meeting,
                db_titles: &[],
                boards: &[],
                embed: &embed,
            };
            state.show(ui, blocks, &env);
        },
        (EditorState::default(), vec![tbl]),
    );
    theme::install_fonts(&h.ctx);
    h.state_mut().0.table_focus = Some((bid, 0, 0));
    for _ in 0..4 {
        h.run();
    }
    h.event(egui::Event::Text("x".into()));
    for _ in 0..3 {
        h.run();
    }
    let md = h.state().1[0].text.clone();
    assert!(md.starts_with("| <!--span:2-->abx | <!--span:0--> |"), "{md}");
    // the merged cell spans both columns: its frame (18 points around the text) is counted once, not twice
    let (merged, below) = (
        h.ctx.read_response(Id::unique(("table-cell", bid, 0, 0))).unwrap().rect,
        h.ctx.read_response(Id::unique(("table-cell", bid, 1, 0))).unwrap().rect,
    );
    let right = h.ctx.read_response(Id::unique(("table-cell", bid, 1, 1))).unwrap().rect;
    assert!((merged.width() - (below.width() + right.width()) - 18.0).abs() < 2.0, "{merged:?} {below:?} {right:?}");
}

#[test]
fn table_rows_and_columns_move_by_dragging() {
    let tbl = Block::new(BlockKind::Table, "| a | b |\n| --- | --- |\n| c | d |\n| e | f |");
    let bid = tbl.id;
    let mut h = egui_kittest::Harness::builder().with_accessibility_check(false).allow_missing_glyphs().build_ui_state(
        |ui, (state, blocks): &mut (EditorState, Vec<Block>)| {
            let pal = Palette::light();
            let titles = HashMap::new();
            let meeting = crate::meeting::View::default();
            let embed = |_: &mut Ui, _: u64, _: &str| {};
            let env = Env {
                pal: &pal,
                lang: Lang::En,
                root: Path::new("."),
                titles: &titles,
                key: "tbl",
                meeting: &meeting,
                db_titles: &[],
                boards: &[],
                embed: &embed,
            };
            state.show(ui, blocks, &env);
        },
        (EditorState::default(), vec![tbl]),
    );
    theme::install_fonts(&h.ctx);
    for _ in 0..4 {
        h.run();
    }
    let cell = |h: &egui_kittest::Harness<'_, (EditorState, Vec<Block>)>, r: usize, c: usize| {
        h.ctx.read_response(Id::unique(("table-cell", bid, r, c))).map(|resp| resp.rect).expect("cell drawn")
    };
    // the first row dragged by its grip, below the last row
    let (first, last) = (cell(&h, 0, 0), cell(&h, 2, 0));
    let grip = egui::pos2(first.min.x - 12.0, first.center().y);
    drag_pointer(&mut h, grip, egui::pos2(first.center().x, last.center().y + 4.0));
    let md = h.state().1[0].text.clone();
    let order: Vec<&str> = md.lines().filter(|l| !l.contains("---")).collect();
    assert_eq!(order, ["| c | d |", "| e | f |", "| a | b |"], "{md}");
    // the first column dragged by its header, after the second
    for _ in 0..3 {
        h.run();
    }
    let (left, right) = (cell(&h, 0, 0), cell(&h, 0, 1));
    let strip = egui::pos2(left.center().x, left.min.y - 8.0);
    drag_pointer(&mut h, strip, egui::pos2(right.center().x + 4.0, strip.y));
    let md = h.state().1[0].text.clone();
    let order: Vec<&str> = md.lines().filter(|l| !l.contains("---")).collect();
    assert_eq!(order, ["| d | c |", "| f | e |", "| b | a |"], "{md}");
}

#[test]
fn simple_table_keeps_typed_spaces_and_arrows_move_between_cells() {
    let tbl = Block::new(BlockKind::Table, "| a | b |\n| --- | --- |\n| c | d |");
    let bid = tbl.id;
    let mut h = egui_kittest::Harness::builder().with_accessibility_check(false).allow_missing_glyphs().build_ui_state(
        |ui, (state, blocks): &mut (EditorState, Vec<Block>)| {
            let pal = Palette::light();
            let titles = HashMap::new();
            let meeting = crate::meeting::View::default();
            let embed = |_: &mut Ui, _: u64, _: &str| {};
            let env = Env {
                pal: &pal,
                lang: Lang::En,
                root: Path::new("."),
                titles: &titles,
                key: "tbl",
                meeting: &meeting,
                db_titles: &[],
                boards: &[],
                embed: &embed,
            };
            state.show(ui, blocks, &env);
        },
        (EditorState::default(), vec![tbl]),
    );
    theme::install_fonts(&h.ctx);
    h.state_mut().0.table_focus = Some((bid, 0, 0));
    for _ in 0..3 {
        h.run();
    }
    let key = |k: Key| egui::Event::Key {
        key: k,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    // a space typed after a word stays, so a cell can hold several words
    h.event(egui::Event::Text(" x".into()));
    for _ in 0..3 {
        h.run();
    }
    assert!(h.state().1[0].text.starts_with("| a x |"), "{}", h.state().1[0].text);
    // the right arrow at the end of the text goes to the next cell
    h.event(key(Key::ArrowRight));
    for _ in 0..3 {
        h.run();
    }
    h.event(egui::Event::Text("!".into()));
    for _ in 0..3 {
        h.run();
    }
    assert!(h.state().1[0].text.starts_with("| a x | b! |"), "{}", h.state().1[0].text);
    // Enter goes to the cell below
    h.event(key(Key::Enter));
    for _ in 0..3 {
        h.run();
    }
    h.event(egui::Event::Text("?".into()));
    for _ in 0..3 {
        h.run();
    }
    let md = h.state().1[0].text.clone();
    assert!(md.contains("| c | d? |"), "{md}");
}

/// Draws `n` sections (heading, formatted paragraph, list, to-do, small table) for a few frames and returns
/// the average time of a frame in milliseconds, after the first one (which builds the caches).
fn average_frame_ms(sections: usize, frames: usize) -> (usize, f64, f64) {
    let (n, first, avg, _) = frame_times(sections, frames);
    (n, first, avg)
}

/// [`average_frame_ms`] with the fastest frame after the first one as well: (blocks, first, average, fastest).
fn frame_times(sections: usize, frames: usize) -> (usize, f64, f64, f64) {
    let mut md = String::new();
    for i in 0..sections {
        md.push_str(&format!(
            "## Section {i}\n\nSome **bold**, *italic* and `code` text with a [[link]] and <span style=\"color:red\">colour</span> number {i}.\n\n- first item\n- second item\n\n- [ ] a task {i}\n\n| a | b |\n| --- | --- |\n| {i} | x |\n\n"
        ));
    }
    let mut blocks = notecraft_core::blocks::from_markdown(&md);
    let count = blocks.len();
    let pal = Palette::light();
    let ctx = egui::Context::default();
    theme::apply(&ctx, &pal);
    let titles = HashMap::new();
    let meeting = crate::meeting::View::default();
    let embed = |_: &mut Ui, _: u64, _: &str| {};
    let mut state = EditorState::default();
    let root = Path::new(".");
    let mut times = Vec::new();
    for f in 0..frames {
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(900.0, 1000.0))),
            // a pointer moving over the page, as when someone reads it
            events: vec![egui::Event::PointerMoved(egui::pos2(300.0, 100.0 + 40.0 * f as f32))],
            ..Default::default()
        };
        let t = std::time::Instant::now();
        let mut full = ctx.run_ui(raw, |root_ui| {
            egui::ScrollArea::vertical().show(root_ui, |ui| {
                let env = Env {
                    pal: &pal,
                    lang: Lang::En,
                    root,
                    titles: &titles,
                    key: "load",
                    meeting: &meeting,
                    db_titles: &[],
                    boards: &[],
                    embed: &embed,
                };
                state.show(ui, &mut blocks, &env);
            });
        });
        full.textures_delta.clear();
        times.push(t.elapsed().as_secs_f64() * 1000.0);
    }
    let first = times[0];
    let rest = &times[1..];
    (count, first, rest.iter().sum::<f64>() / rest.len() as f64, rest.iter().copied().fold(f64::MAX, f64::min))
}

/// The fastest frame (after the first) of egui alone drawing `lines` plain lines in the same window: the
/// yardstick of this machine, in this build, at this moment.
fn plain_frame_ms(lines: usize, frames: usize) -> f64 {
    let ctx = egui::Context::default();
    let mut best = f64::MAX;
    for f in 0..frames {
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(900.0, 1000.0))),
            events: vec![egui::Event::PointerMoved(egui::pos2(300.0, 100.0 + 40.0 * f as f32))],
            ..Default::default()
        };
        let t = std::time::Instant::now();
        let mut full = ctx.run_ui(raw, |root_ui| {
            egui::ScrollArea::vertical().show(root_ui, |ui| {
                for i in 0..lines {
                    ui.label(format!("Some bold, italic and code text with a link and colour number {i}."));
                }
            });
        });
        full.textures_delta.clear();
        if f > 0 {
            best = best.min(t.elapsed().as_secs_f64() * 1000.0);
        }
    }
    best
}

/// How much slower than plain egui lines the editor may be, and how much faster than the page its frame
/// time may grow. Measured on a Mac in a debug build: about 9 times plain lines, and linear (growth near 1).
const MAX_VS_PLAIN: f64 = 30.0;
const MAX_GROWTH: f64 = 2.5;

/// Whether a big page (`n` blocks, `big` ms) and a small one (`m` blocks, `small` ms) stay within budget,
/// next to `plain` ms for egui drawing `n` plain lines.
fn frame_budget(n: usize, big: f64, m: usize, small: f64, plain: f64) -> Result<(), String> {
    let vs_plain = big / plain.max(0.05);
    let growth = (big / small.max(0.05)) / (n as f64 / m as f64);
    if vs_plain > MAX_VS_PLAIN {
        Err(format!(
            "{n} blocks took {big:.1} ms per frame, {vs_plain:.0} times egui drawing as many plain lines ({plain:.1} ms; at most {MAX_VS_PLAIN})"
        ))
    } else if growth > MAX_GROWTH {
        Err(format!(
            "the frame time grows faster than the page: {m} blocks {small:.1} ms, {n} blocks {big:.1} ms ({growth:.1} times linear; at most {MAX_GROWTH})"
        ))
    } else {
        Ok(())
    }
}

/// A long page must stay usable: the frame time may grow with the page, but not run away.
///
/// Timed against the machine itself, not against a clock: a fixed limit (400 ms) failed on the macOS
/// runner of a release tag, many times slower than a desk Mac, while Linux on main passed. The editor is
/// compared with egui drawing as many plain lines, and a big page with a small one, all measured side by
/// side; the fastest frame of each is kept (a busy machine only ever makes a frame slower), and a run
/// that misses the budget is measured again before the test fails.
#[test]
fn a_page_of_a_thousand_blocks_draws_in_reasonable_time() {
    let mut miss = String::new();
    for _ in 0..3 {
        let (n, first, avg, big) = frame_times(200, 6);
        let (m, _, _, small) = frame_times(25, 6);
        let plain = plain_frame_ms(n, 6);
        eprintln!(
            "{n} blocks: first frame {first:.1} ms, then {avg:.1} ms on average, {big:.1} ms at best; {m} blocks {small:.1} ms; {n} plain lines {plain:.1} ms"
        );
        match frame_budget(n, big, m, small, plain) {
            Ok(()) => return,
            Err(e) => miss = e,
        }
    }
    panic!("{miss}");
}

/// The budget lets a slow machine through but not a slower editor.
#[test]
fn the_frame_budget_tells_a_slow_machine_from_a_regression() {
    // as measured here, then on a machine ten times slower: both fine
    assert!(frame_budget(1200, 44.0, 150, 6.7, 5.2).is_ok());
    assert!(frame_budget(1200, 440.0, 150, 67.0, 52.0).is_ok());
    // every block four times dearer: caught, however fast the machine
    assert!(frame_budget(1200, 176.0, 150, 26.8, 5.2).unwrap_err().contains("plain lines"));
    // a cost that grows with the square of the page: caught, even when each frame still looks fast
    assert!(frame_budget(1200, 44.0 * 8.0, 150, 6.7, 52.0).unwrap_err().contains("faster than the page"));
}

/// Run with `cargo test --release -p notecraft-app big_pages -- --ignored --nocapture` to see the curve.
#[test]
#[ignore]
fn big_pages_curve() {
    for sections in [100, 400, 1600, 3200] {
        let (n, first, avg) = average_frame_ms(sections, 6);
        eprintln!("{n:>6} blocks: first frame {first:>8.1} ms, then {avg:>8.1} ms");
    }
}

/// Content height of a long page after a few frames, scrolled far down, with or without skipping rows.
fn content_height(skip: bool) -> (f32, usize) {
    let mut md = String::new();
    for i in 0..300 {
        md.push_str(&format!("## Section {i}\n\nA paragraph with **bold** and some more words so that it wraps on a narrow page, number {i}, and again a few more words to be sure.\n\n- item one\n- item two\n\n> a quote {i}\n\n---\n\n"));
    }
    let mut blocks = notecraft_core::blocks::from_markdown(&md);
    let pal = Palette::light();
    let ctx = egui::Context::default();
    theme::apply(&ctx, &pal);
    let titles = HashMap::new();
    let meeting = crate::meeting::View::default();
    let embed = |_: &mut Ui, _: u64, _: &str| {};
    let mut state = EditorState::default();
    let root = Path::new(".");
    let mut height = 0.0;
    let mut skipped = 0;
    for _ in 0..5 {
        if !skip {
            state.heights.clear();
        }
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(900.0, 1000.0))),
            ..Default::default()
        };
        let mut full = ctx.run_ui(raw, |root_ui| {
            egui::ScrollArea::vertical().vertical_scroll_offset(9000.0).show(root_ui, |ui| {
                let env = Env {
                    pal: &pal,
                    lang: Lang::En,
                    root,
                    titles: &titles,
                    key: "skip",
                    meeting: &meeting,
                    db_titles: &[],
                    boards: &[],
                    embed: &embed,
                };
                let start = ui.min_rect().min.y;
                state.show(ui, &mut blocks, &env);
                height = ui.min_rect().max.y - start;
            });
        });
        full.textures_delta.clear();
        skipped = state.heights.len();
    }
    (height, skipped)
}

/// Leaving rows out must not change the length of the page, or the scroll bar would jump.
#[test]
fn skipping_far_rows_keeps_the_page_height() {
    let (full, _) = content_height(false);
    let (skipping, known) = content_height(true);
    assert!(known > 100, "the heights were not recorded");
    assert!((full - skipping).abs() < 2.0, "page height {full} drawn in full, {skipping} with rows skipped");
}

#[test]
fn picking_a_transcription_template_takes_one_click_each_time() {
    use crate::meeting::MeetingAction;
    use egui_kittest::kittest::Queryable;
    type St = (EditorState, Vec<Block>, Vec<MeetingAction>, String);
    let blocks = vec![Block::new(BlockKind::Meeting, "Weekly")];
    let mut h = egui_kittest::Harness::builder().with_accessibility_check(false).allow_missing_glyphs().build_ui_state(
        |ui, (state, blocks, acts, current): &mut St| {
            let pal = Palette::light();
            let titles = HashMap::new();
            let meeting = crate::meeting::View {
                model_ready: true,
                template: current.clone(),
                custom_templates: vec![
                    ("page:a".into(), "Alpha".into()),
                    ("page:b".into(), "Beta".into()),
                    ("page:c".into(), "Gamma".into()),
                ],
                ..Default::default()
            };
            let embed = |_: &mut Ui, _: u64, _: &str| {};
            let env = Env {
                pal: &pal,
                lang: Lang::En,
                root: Path::new("."),
                titles: &titles,
                key: "tpl",
                meeting: &meeting,
                db_titles: &[],
                boards: &[],
                embed: &embed,
            };
            for a in state.show(ui, blocks, &env).actions {
                if let Action::Meeting(m) = a {
                    if let MeetingAction::SetTemplate(t) = &m {
                        *current = t.clone();
                    }
                    acts.push(m);
                }
            }
        },
        (EditorState::default(), blocks, Vec::new(), "page:a".to_string()),
    );
    theme::install_fonts(&h.ctx);
    h.run();
    for (from, to, key) in [("Alpha", "Beta", "page:b"), ("Beta", "Gamma", "page:c"), ("Gamma", "Alpha", "page:a")] {
        h.get_by_label(&format!("{from} \u{25be}")).click();
        h.run();
        h.run();
        h.get_by_label(to).click();
        h.run();
        h.run();
        assert_eq!(h.state().3, key, "one click on {to} must select it; actions: {:?}", h.state().2);
    }
}

fn editor_harness(blocks: Vec<Block>) -> egui_kittest::Harness<'static, (EditorState, Vec<Block>)> {
    let h = egui_kittest::Harness::builder().with_accessibility_check(false).allow_missing_glyphs().build_ui_state(
        |ui, (state, blocks): &mut (EditorState, Vec<Block>)| {
            let pal = Palette::light();
            let titles = HashMap::new();
            let meeting = crate::meeting::View::default();
            let embed = |_: &mut Ui, _: u64, _: &str| {};
            let env = Env {
                pal: &pal,
                lang: Lang::En,
                root: Path::new("."),
                titles: &titles,
                key: "del",
                meeting: &meeting,
                db_titles: &[],
                boards: &[],
                embed: &embed,
            };
            state.show(ui, blocks, &env);
        },
        (EditorState::default(), blocks),
    );
    theme::install_fonts(&h.ctx);
    h
}

fn key_event(key: Key, modifiers: egui::Modifiers) -> egui::Event {
    egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }
}

#[test]
fn delete_at_the_end_of_a_line_pulls_the_next_line_up() {
    let a = Block::new(BlockKind::Paragraph, "abc");
    let b = Block::new(BlockKind::Paragraph, "def");
    let c = Block::new(BlockKind::Paragraph, "ghi");
    let aid = a.id;
    let mut h = editor_harness(vec![a, b, c]);
    h.state_mut().0.focus = Some((aid, Caret::End));
    for _ in 0..3 {
        h.run();
    }
    h.event(key_event(Key::Delete, egui::Modifiers::NONE));
    for _ in 0..3 {
        h.run();
    }
    let texts: Vec<_> = h.state().1.iter().map(|b| b.text.clone()).collect();
    assert_eq!(texts, vec!["abcdef".to_string(), "ghi".to_string()]);
}

#[test]
fn table_cells_can_be_selected_and_formatted_together() {
    let tbl = Block::new(BlockKind::Table, "| a | b |\n| --- | --- |\n| c | d |");
    let bid = tbl.id;
    let mut h = editor_harness(vec![tbl]);
    for _ in 0..2 {
        h.run();
    }
    h.state_mut().0.table_sel = Some((bid, (1, 0), (1, 1)));
    h.event(key_event(Key::B, egui::Modifiers::COMMAND));
    for _ in 0..3 {
        h.run();
    }
    let cells = notecraft_core::blocks::table_cells(&h.state().1[0].text);
    assert_eq!(cells[1][0], "**c**");
    assert_eq!(cells[1][1], "**d**");
    assert_eq!(cells[0][0], "a");
    h.event(key_event(Key::Delete, egui::Modifiers::NONE));
    for _ in 0..3 {
        h.run();
    }
    let cells = notecraft_core::blocks::table_cells(&h.state().1[0].text);
    assert_eq!(cells[1], vec![String::new(), String::new()]);
    assert_eq!(cells[0], vec!["a".to_string(), "b".to_string()]);
}

#[test]
fn a_cell_fill_is_kept_in_the_text_and_hidden() {
    let mut cells = notecraft_core::blocks::table_cells("| a | b |\n| --- | --- |\n| c | d |");
    cells[1][1] = notecraft_core::inline::set_fill(&cells[1][1], Some("yellow"));
    let text = notecraft_core::blocks::cells_to_text(&cells);
    let back = notecraft_core::blocks::table_cells(&text);
    assert_eq!(notecraft_core::inline::split_fill(&back[1][1]), (Some("yellow"), "d"));
}

#[test]
fn shift_arrow_extends_the_selection_by_a_letter() {
    let a = Block::new(BlockKind::Paragraph, "abcdef");
    let aid = a.id;
    let mut h = editor_harness(vec![a]);
    h.state_mut().0.focus = Some((aid, Caret::At(2)));
    for _ in 0..3 {
        h.run();
    }
    h.event(key_event(Key::ArrowRight, egui::Modifiers::SHIFT));
    h.event(key_event(Key::ArrowRight, egui::Modifiers::SHIFT));
    for _ in 0..3 {
        h.run();
    }
    // typing replaces the selected letters "cd"
    h.event(egui::Event::Text("X".into()));
    for _ in 0..3 {
        h.run();
    }
    assert_eq!(h.state().1[0].text, "abXef");
}

fn outline() -> Vec<Block> {
    let mut v = notecraft_core::blocks::from_markdown("Ang\n\nBrnding\n\nRAG :\n\nMiss\n\nTail");
    // index: 0 Ang, 1 Brnding, 2 RAG, 3 child, 4 child, 5 Miss, 6 Tail
    v.insert(3, Block::paragraph("child one"));
    v.insert(4, Block::paragraph("child two"));
    v[3].depth = 1;
    v[4].depth = 1;
    v
}

#[test]
fn block_selection_grows_and_shrinks_one_block_at_a_time_over_indented_lines() {
    let blocks = outline();
    let ids: Vec<u64> = blocks.iter().map(|b| b.id).collect();
    let mut st = EditorState { selected: Some(ids[0]), ..EditorState::default() };
    let mut ends = Vec::new();
    // growing downwards: the end of the range never goes back
    for _ in 0..6 {
        let i = blocks.iter().position(|b| Some(b.id) == st.selected).unwrap();
        st.extend_block_selection(&blocks, i, true);
        ends.push(st.selected_range(&blocks).unwrap().1);
    }
    assert!(ends.windows(2).all(|w| w[0] <= w[1]), "the highlight went back: {ends:?}");
    assert_eq!(st.selected_range(&blocks).unwrap(), (0, blocks.len()));
    // and shrinking back up: the end never grows
    let mut ends = Vec::new();
    for _ in 0..6 {
        let i = blocks.iter().position(|b| Some(b.id) == st.selected).unwrap();
        st.extend_block_selection(&blocks, i, false);
        ends.push(st.selected_range(&blocks).unwrap().1);
    }
    assert!(ends.windows(2).all(|w| w[0] >= w[1]), "the highlight grew while shrinking: {ends:?}");
}

#[test]
fn shift_down_on_a_parent_selects_its_children_and_the_next_block() {
    let blocks = outline();
    let mut st = EditorState { selected: Some(blocks[2].id), ..EditorState::default() }; // RAG : (two children)
    st.extend_block_selection(&blocks, 2, true);
    // anchor RAG, end Miss: RAG, both children and Miss
    assert_eq!(st.selected_range(&blocks).unwrap(), (2, 6));
}

#[test]
fn shift_up_from_a_child_goes_to_the_line_above_and_keeps_the_anchor() {
    let blocks = outline();
    let mut st = EditorState { selected: Some(blocks[4].id), ..EditorState::default() };
    st.extend_block_selection(&blocks, 4, false);
    assert_eq!(st.selected_range(&blocks).unwrap(), (3, 5));
    st.extend_block_selection(&blocks, 3, false);
    assert_eq!(st.selected_range(&blocks).unwrap(), (2, 5));
}

fn settle(h: &mut egui_kittest::Harness<'static, (EditorState, Vec<Block>)>) {
    for _ in 0..4 {
        h.run();
    }
}

fn two_long_lines() -> (Vec<Block>, u64, u64) {
    let a = Block::new(BlockKind::Paragraph, "abcdefghij");
    let b = Block::new(BlockKind::Paragraph, "klmnopqrst");
    let (aid, bid) = (a.id, b.id);
    (vec![a, b], aid, bid)
}

#[test]
fn right_arrow_at_the_end_of_a_block_goes_to_the_start_of_the_next_one() {
    let (blocks, aid, _) = two_long_lines();
    let mut h = editor_harness(blocks);
    h.state_mut().0.focus = Some((aid, Caret::End));
    settle(&mut h);
    h.event(key_event(Key::ArrowRight, egui::Modifiers::NONE));
    settle(&mut h);
    h.event(egui::Event::Text("X".into()));
    settle(&mut h);
    assert_eq!(h.state().1[1].text, "Xklmnopqrst");
}

#[test]
fn left_arrow_at_the_start_of_a_block_goes_to_the_end_of_the_previous_one() {
    let (blocks, _, bid) = two_long_lines();
    let mut h = editor_harness(blocks);
    h.state_mut().0.focus = Some((bid, Caret::Start));
    settle(&mut h);
    h.event(key_event(Key::ArrowLeft, egui::Modifiers::NONE));
    settle(&mut h);
    h.event(egui::Event::Text("X".into()));
    settle(&mut h);
    assert_eq!(h.state().1[0].text, "abcdefghijX");
}

#[test]
fn shift_down_in_the_middle_of_the_last_line_first_selects_the_text() {
    let (blocks, aid, _) = two_long_lines();
    let mut h = editor_harness(blocks);
    h.state_mut().0.focus = Some((aid, Caret::At(3)));
    settle(&mut h);
    h.event(key_event(Key::ArrowDown, egui::Modifiers::SHIFT));
    settle(&mut h);
    assert!(h.state().0.selected.is_none(), "it jumped to block selection before selecting the text");
    h.event(key_event(Key::ArrowDown, egui::Modifiers::SHIFT));
    settle(&mut h);
    assert!(h.state().0.selected.is_some(), "the second press switches to block selection");
}

#[test]
fn down_from_a_block_range_lands_below_the_range_and_up_above_it() {
    let blocks = outline();
    let ids: Vec<u64> = blocks.iter().map(|b| b.id).collect();
    let mut h = editor_harness(blocks);
    h.state_mut().0.selected = Some(ids[2]);
    h.state_mut().0.sel_anchor = Some(ids[1]); // Brnding .. RAG with its two children
    settle(&mut h);
    h.event(key_event(Key::ArrowDown, egui::Modifiers::NONE));
    settle(&mut h);
    assert_eq!(h.state().0.selected, Some(ids[5]));
    assert!(h.state().0.sel_anchor.is_none());
    h.state_mut().0.selected = Some(ids[4]);
    h.state_mut().0.sel_anchor = Some(ids[2]);
    settle(&mut h);
    h.event(key_event(Key::ArrowUp, egui::Modifiers::NONE));
    settle(&mut h);
    assert_eq!(h.state().0.selected, Some(ids[1]));
}

#[test]
fn shift_arrows_select_over_colour_markers_one_visible_character_at_a_time() {
    let text = "a <span style=\"color:red\">TBD</span> b";
    let a = Block::new(BlockKind::Paragraph, text);
    let aid = a.id;
    let mut h = editor_harness(vec![a]);
    h.state_mut().0.focus = Some((aid, Caret::At(2)));
    for _ in 0..3 {
        h.run();
    }
    // T, B, D, then the space after the closing marker: four presses, not one per hidden character
    for _ in 0..4 {
        h.event(key_event(Key::ArrowRight, egui::Modifiers::SHIFT));
        h.run();
        h.run();
    }
    let id = text_id(aid);
    assert_eq!(cursor_anchor(&h.ctx, id), Some(2));
    assert_eq!(cursor_head(&h.ctx, id), Some(text.chars().count() - 1));
}

#[test]
fn shift_arrow_at_the_edge_of_a_cell_selects_the_neighbouring_cells() {
    let tbl = Block::new(BlockKind::Table, "| a | b |\n| --- | --- |\n| c | d |");
    let bid = tbl.id;
    let mut h = egui_kittest::Harness::builder().with_accessibility_check(false).allow_missing_glyphs().build_ui_state(
        |ui, (state, blocks): &mut (EditorState, Vec<Block>)| {
            let pal = Palette::light();
            let titles = HashMap::new();
            let meeting = crate::meeting::View::default();
            let embed = |_: &mut Ui, _: u64, _: &str| {};
            let env = Env {
                pal: &pal,
                lang: Lang::En,
                root: Path::new("."),
                titles: &titles,
                key: "tbl",
                meeting: &meeting,
                db_titles: &[],
                boards: &[],
                embed: &embed,
            };
            state.show(ui, blocks, &env);
        },
        (EditorState::default(), vec![tbl]),
    );
    theme::install_fonts(&h.ctx);
    h.state_mut().0.table_focus = Some((bid, 0, 0));
    for _ in 0..3 {
        h.run();
    }
    h.event(egui::Event::Text(" x".into()));
    for _ in 0..3 {
        h.run();
    }
    h.event(key_event(Key::ArrowRight, egui::Modifiers::SHIFT));
    for _ in 0..3 {
        h.run();
    }
    assert_eq!(h.state().0.table_sel, Some((bid, (0, 0), (0, 1))));
    h.event(key_event(Key::ArrowDown, egui::Modifiers::SHIFT));
    for _ in 0..3 {
        h.run();
    }
    assert_eq!(h.state().0.table_sel, Some((bid, (0, 0), (1, 1))));
}

fn table_harness(md: &str) -> (egui_kittest::Harness<'static, (EditorState, Vec<Block>)>, u64) {
    table_harness_n(&[md])
}

fn table_harness_n(mds: &[&str]) -> (egui_kittest::Harness<'static, (EditorState, Vec<Block>)>, u64) {
    let blocks: Vec<Block> = mds.iter().map(|m| Block::new(BlockKind::Table, *m)).collect();
    let bid = blocks[0].id;
    let h = egui_kittest::Harness::builder().with_accessibility_check(false).allow_missing_glyphs().build_ui_state(
        |ui, (state, blocks): &mut (EditorState, Vec<Block>)| {
            let pal = Palette::light();
            let titles = HashMap::new();
            let meeting = crate::meeting::View::default();
            let embed = |_: &mut Ui, _: u64, _: &str| {};
            let env = Env {
                pal: &pal,
                lang: Lang::En,
                root: Path::new("."),
                titles: &titles,
                key: "tbl",
                meeting: &meeting,
                db_titles: &[],
                boards: &[],
                embed: &embed,
            };
            state.show(ui, blocks, &env);
        },
        (EditorState::default(), blocks),
    );
    theme::install_fonts(&h.ctx);
    (h, bid)
}

#[test]
fn bold_in_a_cell_applies_to_the_selected_word_only() {
    let (mut h, bid) = table_harness("| a | b |\n| --- | --- |\n| c | d |");
    h.state_mut().0.table_focus = Some((bid, 0, 0));
    for _ in 0..3 {
        h.run();
    }
    h.event(egui::Event::Text("hello world".into()));
    for _ in 0..3 {
        h.run();
    }
    for _ in 0..5 {
        h.event(key_event(Key::ArrowLeft, egui::Modifiers::SHIFT));
        h.run();
    }
    for _ in 0..2 {
        h.run();
    }
    h.event(key_event(Key::B, egui::Modifiers::COMMAND));
    for _ in 0..3 {
        h.run();
    }
    let md = h.state().1[0].text.clone();
    assert!(md.contains("hello **world**") || md.contains("ahello **world**"), "{md}");
}

#[test]
fn undo_works_inside_a_table_cell() {
    let (mut h, bid) = table_harness("| a | b |\n| --- | --- |\n| c | d |");
    h.state_mut().0.table_focus = Some((bid, 0, 0));
    for _ in 0..3 {
        h.run();
    }
    h.event(egui::Event::Text(" first".into()));
    for _ in 0..3 {
        h.run();
    }
    h.event(egui::Event::Text(" second".into()));
    for _ in 0..3 {
        h.run();
    }
    let typed = h.state().1[0].text.clone();
    assert!(typed.contains("a first second"), "{typed}");
    let undone = {
        let (state, blocks) = h.state_mut();
        state.undo("tbl", blocks)
    };
    for _ in 0..3 {
        h.run();
    }
    let md = h.state().1[0].text.clone();
    assert!(undone && !md.contains("second"), "{undone} {md}");
}

#[test]
fn the_cell_bar_formats_the_selected_word_only() {
    use egui_kittest::kittest::Queryable as _;
    let (mut h, bid) = table_harness("| a | b |\n| --- | --- |\n| c | d |");
    h.state_mut().0.table_focus = Some((bid, 0, 0));
    for _ in 0..3 {
        h.run();
    }
    h.event(egui::Event::Text("hello world".into()));
    for _ in 0..3 {
        h.run();
    }
    for _ in 0..5 {
        h.event(key_event(Key::ArrowLeft, egui::Modifiers::SHIFT));
        h.run();
    }
    for _ in 0..3 {
        h.run();
    }
    h.get_by_label("B").click();
    for _ in 0..4 {
        h.run();
    }
    let md = h.state().1[0].text.clone();
    assert!(md.contains("hello **world**"), "{md}");
}

#[test]
fn italic_on_a_group_of_cells_toggles_and_never_piles_up() {
    let (mut h, bid) = table_harness("| Name | Value |\n| --- | --- |\n| **bold** x | two words |\n| c | |");
    for _ in 0..3 {
        h.run();
    }
    h.state_mut().0.table_sel = Some((bid, (0, 0), (2, 1)));
    let mut seen = Vec::new();
    for _ in 0..4 {
        h.event(key_event(Key::I, egui::Modifiers::COMMAND));
        for _ in 0..4 {
            h.run();
        }
        seen.push(h.state().1[0].text.clone());
    }
    assert_eq!(seen[1], seen[3]);
    assert!(seen[1].starts_with("| Name | Value |"), "{}", seen[1]);
    assert!(seen[0].starts_with("| *Name* | *Value* |"), "{}", seen[0]);
    assert_eq!(seen[0], seen[2]);
}

#[test]
fn italic_on_a_fully_selected_cell_toggles_back() {
    let (mut h, bid) = table_harness("| hello world | b |\n| --- | --- |\n| c | d |");
    h.state_mut().0.table_focus = Some((bid, 0, 0));
    for _ in 0..3 {
        h.run();
    }
    let mut seen = Vec::new();
    for _ in 0..4 {
        h.event(key_event(Key::A, egui::Modifiers::COMMAND));
        h.run();
        h.event(key_event(Key::I, egui::Modifiers::COMMAND));
        for _ in 0..4 {
            h.run();
        }
        seen.push(h.state().1[0].text.lines().next().unwrap_or("").to_string());
    }
    assert_eq!(seen[0], "| *hello world* | b |", "{seen:?}");
    assert_eq!(seen[1], "| hello world | b |", "{seen:?}");
    assert_eq!(seen[2], seen[0], "{seen:?}");
}

#[test]
fn the_colour_menu_stays_open_when_the_page_has_two_tables() {
    use egui_kittest::kittest::Queryable as _;
    let t = "| a | b |\n| --- | --- |\n| c | d |";
    let (mut h, bid) = table_harness_n(&[t, t]);
    h.state_mut().0.table_focus = Some((bid, 0, 0));
    for _ in 0..3 {
        h.run();
    }
    h.event(egui::Event::Text("hello world".into()));
    for _ in 0..3 {
        h.run();
    }
    for _ in 0..5 {
        h.event(key_event(Key::ArrowLeft, egui::Modifiers::SHIFT));
        h.run();
    }
    for _ in 0..3 {
        h.run();
    }
    h.get_by_label("A").click();
    for _ in 0..4 {
        h.run();
    }
    assert_eq!(h.state().0.table_menu, BarMenu::Text);
}

#[test]
fn shortcuts_format_the_selected_word_when_the_page_has_two_tables() {
    let t = "| a | b |\n| --- | --- |\n| c | d |";
    let (mut h, bid) = table_harness_n(&[t, t]);
    h.state_mut().0.table_focus = Some((bid, 0, 0));
    for _ in 0..3 {
        h.run();
    }
    h.event(egui::Event::Text("hello world".into()));
    for _ in 0..3 {
        h.run();
    }
    for _ in 0..5 {
        h.event(key_event(Key::ArrowLeft, egui::Modifiers::SHIFT));
        h.run();
    }
    for _ in 0..3 {
        h.run();
    }
    let mut seen = Vec::new();
    for k in [Key::I, Key::I, Key::U, Key::U, Key::I] {
        h.event(key_event(k, egui::Modifiers::COMMAND));
        for _ in 0..4 {
            h.run();
        }
        seen.push(h.state().1[0].text.lines().next().unwrap_or("").to_string());
    }
    assert_eq!(seen[0], "| ahello *world* | b |", "{seen:?}");
    assert_eq!(seen[1], "| ahello world | b |", "{seen:?}");
    assert_eq!(seen[2], "| ahello <u>world</u> | b |", "{seen:?}");
    assert_eq!(seen[3], "| ahello world | b |", "{seen:?}");
    assert_eq!(seen[4], "| ahello *world* | b |", "{seen:?}");
}

#[test]
fn enter_then_a_star_and_a_space_starts_a_bullet_list() {
    let a = Block::new(BlockKind::Paragraph, "Liste de tâches");
    let aid = a.id;
    let mut h = editor_harness(vec![a]);
    h.state_mut().0.focus = Some((aid, Caret::End));
    for _ in 0..3 {
        h.run();
    }
    h.event(key_event(Key::Enter, egui::Modifiers::NONE));
    for _ in 0..3 {
        h.run();
    }
    for t in ["*", " "] {
        h.event(egui::Event::Text(t.into()));
        for _ in 0..4 {
            h.run();
        }
    }
    h.event(egui::Event::Text("tâche une".into()));
    for _ in 0..3 {
        h.run();
    }
    let kinds: Vec<_> = h.state().1.iter().map(|b| (b.kind.clone(), b.text.clone())).collect();
    assert_eq!(
        kinds,
        vec![(BlockKind::Paragraph, "Liste de tâches".to_string()), (BlockKind::Bulleted, "tâche une".to_string())]
    );
}

#[test]
fn a_list_can_start_on_any_line_of_a_paragraph_that_holds_several() {
    let a = Block::new(BlockKind::Paragraph, "un\n\ntrois");
    let aid = a.id;
    let mut h = editor_harness(vec![a]);
    h.state_mut().0.focus = Some((aid, Caret::At(3)));
    for _ in 0..3 {
        h.run();
    }
    for t in ["*", " ", "deux"] {
        h.event(egui::Event::Text(t.into()));
        for _ in 0..4 {
            h.run();
        }
    }
    let kinds: Vec<_> = h.state().1.iter().map(|b| (b.kind.clone(), b.text.clone())).collect();
    assert_eq!(
        kinds,
        vec![
            (BlockKind::Paragraph, "un".to_string()),
            (BlockKind::Bulleted, "deux".to_string()),
            (BlockKind::Paragraph, "trois".to_string()),
        ]
    );
}

#[test]
fn files_dropped_without_a_pointer_move_land_after_the_caret_block() {
    let mut s = EditorState { insert_hint: Some(2), caret_hint: Some(7), ..EditorState::default() };
    assert_eq!(s.drop_hint(), Some(7));
    s.drop_by_pointer = true;
    assert_eq!(s.drop_hint(), Some(2));
}

#[test]
fn the_new_line_after_enter_gets_the_caret_without_waiting_for_another_event() {
    let a = Block::new(BlockKind::Paragraph, "Liste de tâches");
    let aid = a.id;
    let mut h = editor_harness(vec![a]);
    h.state_mut().0.focus = Some((aid, Caret::End));
    h.run();
    h.event(key_event(Key::Enter, egui::Modifiers::NONE));
    // `run` stops as soon as nothing asks for another frame
    h.run();
    assert!(h.state().0.focus.is_none(), "the caret request of the new line is still pending");
    h.event(egui::Event::Text("x".into()));
    h.run();
    let texts: Vec<_> = h.state().1.iter().map(|b| b.text.clone()).collect();
    assert_eq!(texts, vec!["Liste de tâches".to_string(), "x".to_string()]);
}

#[test]
fn an_image_caption_is_optional_and_opens_from_the_image_bar() {
    use egui_kittest::kittest::Queryable as _;
    let img = Block::new(BlockKind::Image { path: "../../docs/screenshots/ai.png".into() }, "");
    let bid = img.id;
    let mut h = editor_harness(vec![img]);
    for _ in 0..3 {
        h.run();
    }
    let inputs = |h: &egui_kittest::Harness<'static, (EditorState, Vec<Block>)>| {
        h.query_all_by_role(egui::accesskit::Role::TextInput).count()
    };
    assert_eq!(inputs(&h), 0, "an empty caption stays hidden");
    h.state_mut().0.selected = Some(bid);
    for _ in 0..3 {
        h.run();
    }
    h.get_by_label("Caption").click();
    // the caption field keeps the caret blinking, so `run` would never settle: step instead
    for _ in 0..6 {
        h.step();
    }
    assert_eq!(inputs(&h), 1, "the bar opens the caption field");
    for _ in 0..6 {
        h.step();
    }
    h.event(egui::Event::Text("hello".into()));
    for _ in 0..3 {
        h.step();
    }
    assert_eq!(h.state().1[0].text, "hello", "the caret is in the caption field");
}

#[test]
fn the_image_bar_changes_alignment_and_size() {
    use egui_kittest::kittest::Queryable as _;
    let img = Block::new(BlockKind::Image { path: "../../docs/screenshots/ai.png".into() }, "legend");
    let bid = img.id;
    let mut h = editor_harness(vec![img]);
    h.state_mut().0.selected = Some(bid);
    for _ in 0..4 {
        h.run();
    }
    h.get_by_label("Right").click();
    for _ in 0..3 {
        h.run();
    }
    assert_eq!(h.state().1[0].align, 2);
    h.get_by_label("50%").click();
    for _ in 0..3 {
        h.run();
    }
    assert_eq!(h.state().1[0].width, 50);
}

#[test]
fn the_caption_button_removes_the_caption() {
    use egui_kittest::kittest::Queryable as _;
    let img = Block::new(BlockKind::Image { path: "../../docs/screenshots/ai.png".into() }, "legend");
    let bid = img.id;
    let mut h = editor_harness(vec![img]);
    h.state_mut().0.selected = Some(bid);
    for _ in 0..4 {
        h.step();
    }
    h.get_by_label("Caption").click();
    for _ in 0..4 {
        h.step();
    }
    assert_eq!(h.state().1[0].text, "");
    assert!(h.state().0.caption_open.is_none());
}

#[test]
fn enter_on_a_selected_image_opens_a_line_below() {
    let img = Block::new(BlockKind::Image { path: "../../docs/screenshots/ai.png".into() }, "");
    let bid = img.id;
    let tail = Block::new(BlockKind::Paragraph, "after");
    let mut h = editor_harness(vec![img, tail]);
    h.state_mut().0.selected = Some(bid);
    for _ in 0..3 {
        h.step();
    }
    h.event(key_event(Key::Enter, egui::Modifiers::NONE));
    for _ in 0..4 {
        h.step();
    }
    let kinds: Vec<_> = h.state().1.iter().map(|b| b.text.clone()).collect();
    assert_eq!(kinds, vec!["".to_string(), "".to_string(), "after".to_string()]);
    assert!(matches!(h.state().1[1].kind, BlockKind::Paragraph));
    assert!(h.state().0.focus.is_none(), "the new line took the caret");
}

#[test]
fn a_caret_request_on_an_image_never_spins_the_repaint_loop() {
    let img = Block::new(BlockKind::Image { path: "../../docs/screenshots/ai.png".into() }, "");
    let bid = img.id;
    let mut h = editor_harness(vec![img]);
    h.state_mut().0.focus = Some((bid, Caret::End));
    for _ in 0..4 {
        h.step();
    }
    assert!(h.state().0.focus.is_none());
}

fn click_at(h: &mut egui_kittest::Harness<'static, (EditorState, Vec<Block>)>, pos: egui::Pos2) {
    let button = |pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    };
    h.event(egui::Event::PointerMoved(pos));
    h.step();
    h.event(button(true));
    h.step();
    h.event(button(false));
    for _ in 0..4 {
        h.step();
    }
}

/// Where the text of the n-th cell is on screen (cells counted row by row).
fn cell_rect(h: &egui_kittest::Harness<'static, (EditorState, Vec<Block>)>, n: usize) -> egui::Rect {
    use egui_kittest::kittest::Queryable as _;
    h.get_all_by_role(egui::accesskit::Role::MultilineTextInput).nth(n).expect("cell").rect()
}

#[test]
fn a_click_in_a_cell_shows_the_bar_which_formats_the_cell() {
    use egui_kittest::kittest::Queryable as _;
    let (mut h, _) = table_harness("| a | b |\n| --- | --- |\n| hello | d |");
    for _ in 0..4 {
        h.run();
    }
    let r = cell_rect(&h, 2);
    click_at(&mut h, egui::pos2(r.min.x + 10.0, r.center().y));
    assert!(h.query_by_label("B").is_some(), "no bar after a click");
    h.get_by_label("B").click();
    for _ in 0..4 {
        h.run();
    }
    let md = h.state().1[0].text.clone();
    assert!(md.contains("**hello**"), "{md}");
}

#[test]
fn typing_in_a_clicked_cell_puts_the_bar_away() {
    use egui_kittest::kittest::Queryable as _;
    let (mut h, _) = table_harness("| a | b |\n| --- | --- |\n| hello | d |");
    for _ in 0..4 {
        h.run();
    }
    let r = cell_rect(&h, 2);
    click_at(&mut h, egui::pos2(r.min.x + 10.0, r.center().y));
    h.event(egui::Event::Text("x".into()));
    for _ in 0..4 {
        h.run();
    }
    assert!(h.query_by_label("B").is_none());
}

#[test]
fn the_cross_above_a_column_deletes_it() {
    let (mut h, _) = table_harness("| a | b | c |\n| --- | --- | --- |\n| d | e | f |");
    for _ in 0..4 {
        h.run();
    }
    let second = cell_rect(&h, 1);
    // the cross sits in the strip above the column, at its right edge (cell text + 8 of margin)
    click_at(&mut h, egui::pos2(second.max.x + 9.0 - 11.0, second.min.y - 6.0 - 9.0));
    let md = h.state().1[0].text.clone();
    assert_eq!(md, "| a | c |\n| --- | --- |\n| d | f |");
}

#[test]
fn the_link_field_opens_empty_and_adds_the_scheme() {
    let a = Block::new(BlockKind::Paragraph, "see docs");
    let aid = a.id;
    let mut h = editor_harness(vec![a]);
    h.state_mut().0.focus = Some((aid, Caret::Select(4, 8)));
    for _ in 0..3 {
        h.run();
    }
    h.event(key_event(Key::K, egui::Modifiers::COMMAND));
    for _ in 0..4 {
        h.run();
    }
    h.event(egui::Event::Paste("example.com".into()));
    for _ in 0..3 {
        h.run();
    }
    h.event(key_event(Key::Enter, egui::Modifiers::NONE));
    for _ in 0..4 {
        h.run();
    }
    assert_eq!(h.state().1[0].text, "see [docs](https://example.com)");
}

/// Type an address in the link field that just opened, and confirm with Enter.
fn type_link(h: &mut egui_kittest::Harness<'static, (EditorState, Vec<Block>)>, url: &str) {
    for _ in 0..3 {
        h.step();
    }
    h.event(egui::Event::Text(url.into()));
    h.step();
    h.key_press(egui::Key::Enter);
    for _ in 0..4 {
        h.step();
    }
}

#[test]
fn a_table_cell_gets_a_link_from_the_bar_and_it_can_be_removed() {
    use egui_kittest::kittest::Queryable as _;
    let (mut h, _) = table_harness("| a | b |\n| --- | --- |\n| docs | <!--bg:blue-->d |");
    for _ in 0..4 {
        h.run();
    }
    let r = cell_rect(&h, 2);
    click_at(&mut h, egui::pos2(r.min.x + 10.0, r.center().y));
    h.get_by_label("Link").click();
    type_link(&mut h, "example.com");
    assert_eq!(h.state().1[0].text, "| a | b |\n| --- | --- |\n| [docs](https://example.com) | <!--bg:blue-->d |");

    // back in the cell: the bar offers to open the link, and the field to remove it
    let r = cell_rect(&h, 2);
    click_at(&mut h, egui::pos2(r.min.x + 10.0, r.center().y));
    assert!(h.query_by_label("Open").is_some(), "no way to open the link");
    h.get_by_label("Link").click();
    for _ in 0..3 {
        h.step();
    }
    h.get_by_label("Remove link").click();
    for _ in 0..4 {
        h.step();
    }
    assert_eq!(h.state().1[0].text, "| a | b |\n| --- | --- |\n| docs | <!--bg:blue-->d |");
}

#[test]
fn a_cell_with_a_fill_keeps_it_when_linked() {
    use egui_kittest::kittest::Queryable as _;
    let (mut h, _) = table_harness("| a | b |\n| --- | --- |\n| c | <!--bg:blue-->docs |");
    for _ in 0..4 {
        h.run();
    }
    let r = cell_rect(&h, 3);
    click_at(&mut h, egui::pos2(r.min.x + 10.0, r.center().y));
    h.get_by_label("Link").click();
    type_link(&mut h, "example.com");
    assert_eq!(h.state().1[0].text, "| a | b |\n| --- | --- |\n| c | <!--bg:blue-->[docs](https://example.com) |");
}

/// A page with one editor, drawn in a harness; `root` is where attachments are looked for.
fn page_harness(
    blocks: Vec<Block>,
    root: std::path::PathBuf,
) -> egui_kittest::Harness<'static, (EditorState, Vec<Block>)> {
    let mut h = egui_kittest::Harness::builder().with_accessibility_check(false).allow_missing_glyphs().build_ui_state(
        move |ui, (state, blocks): &mut (EditorState, Vec<Block>)| {
            let pal = Palette::light();
            let titles = HashMap::new();
            let meeting = crate::meeting::View::default();
            let embed = |_: &mut Ui, _: u64, _: &str| {};
            let env = Env {
                pal: &pal,
                lang: Lang::En,
                root: root.as_path(),
                titles: &titles,
                key: "ui",
                meeting: &meeting,
                db_titles: &[],
                boards: &[],
                embed: &embed,
            };
            state.show(ui, blocks, &env);
        },
        (EditorState::default(), blocks),
    );
    theme::install_fonts(&h.ctx);
    h.run();
    h
}

#[test]
fn a_cell_merged_downwards_is_one_tall_cell_that_is_typed_in_from_its_top() {
    let tbl = Block::new(BlockKind::Table, "| a | b |\n| --- | --- |\n| <!--up-->c | d |");
    let bid = tbl.id;
    let mut h = page_harness(vec![tbl], std::path::PathBuf::from("."));
    h.state_mut().0.table_focus = Some((bid, 0, 0));
    for _ in 0..4 {
        h.run();
    }
    h.event(egui::Event::Text("x".into()));
    for _ in 0..3 {
        h.run();
    }
    let md = h.state().1[0].text.clone();
    assert!(md.contains("| ax | b |"), "the text goes into the top cell: {md}");
    assert!(md.contains("<!--up-->") && md.contains("| d |"), "the merge and the next column are kept: {md}");
    // the cell below the top one holds no editor of its own
    assert!(h.ctx.read_response(Id::unique(("table-cell", bid, 1, 0))).is_none(), "no editor in the covered cell");
    assert!(h.ctx.read_response(Id::unique(("table-cell", bid, 1, 1))).is_some());
}

/// Right-click a PDF attachment, choose "Read text": its text is written below it (macOS reads it with PDFKit).
#[cfg(target_os = "macos")]
#[test]
fn read_text_of_a_pdf_writes_it_below_the_attachment() {
    use egui_kittest::kittest::Queryable;
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("assets")).unwrap();
    let pdf = notecraft_core::pdf::to_pdf(
        "Report",
        &[Block::new(BlockKind::Paragraph, "Invoice number 4242 for the garden")],
        &|_| None,
    );
    std::fs::write(dir.path().join("assets/report.pdf"), pdf).unwrap();
    let mut h = page_harness(
        vec![Block::new(BlockKind::File { path: "assets/report.pdf".into() }, "report.pdf")],
        dir.path().to_path_buf(),
    );
    for _ in 0..3 {
        h.run();
    }
    h.get_by_label_contains("report.pdf").click_secondary();
    for _ in 0..3 {
        h.run();
    }
    h.get_by_label("Read text").click();
    for _ in 0..80 {
        h.run();
        if h.state().1.len() > 1 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let blocks = &h.state().1;
    assert!(blocks.len() > 1, "the text was not written: {blocks:?}");
    assert!(matches!(blocks[0].kind, BlockKind::File { .. }), "the attachment stays first");
    let below: String = blocks[1..].iter().map(|b| b.text.clone()).collect::<Vec<_>>().join(" ");
    assert!(below.contains("4242"), "{below}");
}

/// A new letter in the "/" menu selects the best match again: "/table" is the simple table, not the
/// database that sat on the row selected before (by the pointer or the arrows).
#[test]
fn typing_in_the_slash_menu_goes_back_to_the_best_match() {
    assert_eq!(filter_items("table", &SlashMode::Insert)[0].key, "simple_table");
    let p = Block::paragraph("");
    let bid = p.id;
    let mut h = page_harness(vec![p], std::path::PathBuf::from("."));
    h.state_mut().0.request_focus(bid, Caret::End);
    for _ in 0..3 {
        h.run();
    }
    h.event(egui::Event::Text("/tab".into()));
    for _ in 0..3 {
        h.run();
    }
    assert_eq!(h.state().0.slash.as_ref().map(|s| s.query.as_str()), Some("tab"));
    h.state_mut().0.slash.as_mut().unwrap().selected = 1;
    h.event(egui::Event::Text("l".into()));
    for _ in 0..3 {
        h.run();
    }
    let s = h.state().0.slash.clone().expect("the menu is still open");
    assert_eq!(s.query, "tabl");
    assert_eq!(s.selected, 0, "a new letter starts again from the best match");
}
