//! The database controls driven like a person would: real clicks on a headless egui, no window.

use super::*;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;

fn props() -> Vec<Property> {
    let dir = tempfile::tempdir().unwrap();
    let mut ws = Workspace::open(dir.path().join("w")).unwrap();
    let db = ws.create_database(None, "T").unwrap();
    ws.add_property(&db, "Done", PropKind::Checkbox).unwrap();
    ws.dbs[&db].schema.properties.clone()
}

fn filter_harness(group: database::FilterGroup) -> Harness<'static, (database::FilterGroup, Vec<Property>, bool)> {
    Harness::builder().build_ui_state(
        |ui, (group, props, changed)| filter_group_ui(ui, group, props, Lang::En, "t", 0, changed),
        (group, props(), false),
    )
}

fn rule(p: &Property) -> database::Filter {
    database::Filter { prop: p.id.clone(), op: FilterOp::for_kind(p.kind)[0], value: String::new() }
}

#[test]
fn the_button_for_a_new_view_stays_in_a_narrow_window() {
    let dir = tempfile::tempdir().unwrap();
    let mut ws = Workspace::open(dir.path().join("w")).unwrap();
    let db = ws.create_database(None, "T").unwrap();
    for name in ["North house", "South house", "East house", "West house", "Old house", "New house"] {
        ws.dbs.get_mut(&db).unwrap().schema.views.push(View::new(name, ViewKind::Board));
    }
    let pal = Palette::light();
    let mut h = Harness::builder().with_size(Vec2::new(640.0, 700.0)).build_ui_state(
        move |ui, (dbui, ws, actions): &mut State| {
            ui.ctx().set_missing_glyph_policy(egui::epaint::text::MissingGlyphPolicy::Tofu);
            actions.extend(dbui.show(ui, ws, &db, &pal, Lang::En))
        },
        (DbUi::default(), ws, Vec::new()),
    );
    h.run();
    let plus = h.get_by_label("+").rect();
    assert!(plus.right() <= 640.0, "{plus:?}");
}

#[test]
fn filter_groups_can_be_added_nested_two_deep_and_no_deeper() {
    let p = props();
    let mut h = filter_harness(database::FilterGroup { rules: vec![rule(&p[0])], ..Default::default() });
    h.run();
    assert_eq!(h.get_all_by_label("+  Add filter group").count(), 1);
    h.get_by_label("+  Add filter group").click();
    h.run();
    assert_eq!(h.state().0.groups.len(), 1);
    assert!(h.state().2, "the change is reported so the view is saved");
    assert_eq!(h.get_all_by_label("+  Add filter group").count(), 2, "root and first level");
    // second level: through the button of the nested group, drawn before the root's own buttons
    h.get_all_by_label("+  Add filter group").next().unwrap().click();
    h.run();
    assert_eq!(h.state().0.groups[0].groups.len(), 1);
    assert_eq!(h.get_all_by_label("+  Add filter group").count(), 2, "the deepest level offers no more groups");
    assert_eq!(h.get_all_by_label("Group").count(), 2);
}

#[test]
fn the_and_or_switch_appears_with_two_entries_and_changes_the_mode() {
    let p = props();
    let mut h = filter_harness(database::FilterGroup { rules: vec![rule(&p[0])], ..Default::default() });
    h.run();
    assert!(h.query_by_label("Or").is_none(), "a single rule needs no switch");
    h.get_by_label("+  Add a filter").click();
    h.run();
    assert_eq!(h.state().0.rules.len(), 2);
    assert_eq!(h.state().0.mode, FilterMode::And);
    h.get_by_label("Or").click();
    h.run();
    assert_eq!(h.state().0.mode, FilterMode::Or);
}

#[test]
fn removing_a_nested_group_leaves_the_others_alone() {
    let p = props();
    let inner = database::FilterGroup { rules: vec![rule(&p[0])], ..Default::default() };
    let group =
        database::FilterGroup { rules: vec![rule(&p[0])], groups: vec![inner.clone(), inner], ..Default::default() };
    let mut h = filter_harness(group);
    h.run();
    assert_eq!(h.state().0.groups.len(), 2);
    // the root rule's remove button comes first, then for each group its header's and its rule's
    let crosses: Vec<_> = h.get_all_by_label("Remove").collect();
    assert_eq!(crosses.len(), 5, "1 root rule + 2 headers + 2 nested rules");
    crosses[1].click();
    h.run();
    assert_eq!(h.state().0.groups.len(), 1);
    assert_eq!(h.state().0.rules.len(), 1);
}

#[test]
fn the_dashboard_shows_counts_sums_and_ticked_boxes() {
    let dir = tempfile::tempdir().unwrap();
    let mut ws = Workspace::open(dir.path().join("w")).unwrap();
    let db = ws.create_database(None, "Sales").unwrap();
    let amount = ws.add_property(&db, "Amount", PropKind::Number).unwrap();
    let done = ws.add_property(&db, "Paid", PropKind::Checkbox).unwrap();
    for (i, n) in ["10", "20", "30"].iter().enumerate() {
        let id = ws.add_row(&db, None, &format!("r{i}")).unwrap();
        let d = ws.dbs.get_mut(&db).unwrap();
        let (pa, pd) = (
            d.schema.properties.iter().find(|p| p.id == amount).unwrap().clone(),
            d.schema.properties.iter().find(|p| p.id == done).unwrap().clone(),
        );
        let row = d.rows.get_mut(&id).unwrap();
        row.set_value(&pa, notecraft_core::database::PropValue::Number(n.parse().unwrap()));
        row.set_value(&pd, notecraft_core::database::PropValue::Checkbox(i < 2));
    }
    let view = ws.dbs[&db].schema.views[0].clone();
    let pal = Palette::light();
    let mut h = Harness::new_ui_state(
        move |ui, ws: &mut Workspace| dashboard::dashboard(ui, ws, &db, &view, &pal, Lang::En),
        ws,
    );
    h.run();
    assert!(h.query_by_label("Rows").is_some());
    assert!(h.query_by_label("3").is_some(), "three rows");
    assert!(h.query_by_label("Amount · Total").is_some());
    assert!(h.query_by_label("60").is_some(), "10 + 20 + 30");
    assert!(h.query_by_label_contains("Average 20").is_some());
    assert!(h.query_by_label_contains("Min 10").is_some() && h.query_by_label_contains("Max 30").is_some());
}

fn cell_harness(
    kind: PropKind,
    value: Option<notecraft_core::database::PropValue>,
) -> (Harness<'static, (Workspace, Vec<DbAction>, String)>, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let mut ws = Workspace::open(dir.path().join("w")).unwrap();
    let db = ws.create_database(None, "Crew").unwrap();
    let pid = ws.add_property(&db, "Field", kind).unwrap();
    let rid = ws.add_row(&db, None, "Row").unwrap();
    let prop = ws.dbs[&db].schema.properties.iter().find(|p| p.id == pid).unwrap().clone();
    if let Some(v) = value {
        ws.dbs.get_mut(&db).unwrap().rows.get_mut(&rid).unwrap().set_value(&prop, v);
    }
    let h = Harness::builder().with_accessibility_check(false).allow_missing_glyphs().build_ui_state(
        move |ui, (ws, actions, new_option): &mut (Workspace, Vec<DbAction>, String)| {
            let pal = Palette::light();
            cell_editor_for_test(ui, ws, &db, &rid, &prop, &pal, actions, new_option);
        },
        (ws, Vec::new(), String::new()),
    );
    (h, dir)
}

fn cell_editor_for_test(
    ui: &mut Ui,
    ws: &mut Workspace,
    db: &str,
    rid: &str,
    p: &Property,
    pal: &Palette,
    actions: &mut Vec<DbAction>,
    new_option: &mut String,
) {
    cells::cell_editor(ui, ws, db, rid, p, 200.0, pal, Lang::En, actions, new_option);
}

#[test]
fn a_unique_id_shows_its_number_and_offers_nothing_to_edit() {
    let (mut h, _d) = cell_harness(PropKind::UniqueId, None);
    h.run();
    assert!(h.query_by_label("#1").is_some(), "the first row is number 1");
    assert_eq!(h.query_all_by_role(egui::accesskit::Role::Button).count(), 0, "nothing to click");
    assert_eq!(h.query_all_by_role(egui::accesskit::Role::TextInput).count(), 0);
}

#[test]
fn files_show_one_chip_each_and_a_plus_to_add_more() {
    let v = notecraft_core::database::PropValue::Multi(vec!["assets/report.pdf".into(), "assets/photo.png".into()]);
    let (mut h, _d) = cell_harness(PropKind::Files, Some(v));
    h.run();
    assert!(h.query_by_label_contains("report.pdf").is_some() && h.query_by_label_contains("photo.png").is_some());
    assert!(
        h.query_by_label("Add files").is_some() || h.query_by_label_contains("Add file").is_some(),
        "the + button is named"
    );
}

#[test]
fn people_toggle_like_a_multiple_choice_and_a_select_stays_single() {
    let mut person = props()[0].clone();
    person.kind = PropKind::Person;
    let v = cells::toggle_option(&person, &["Ernest".into()], "Marianne");
    assert_eq!(v, notecraft_core::database::PropValue::Multi(vec!["Ernest".into(), "Marianne".into()]));
    let v = cells::toggle_option(&person, &["Ernest".into(), "Marianne".into()], "Ernest");
    assert_eq!(v, notecraft_core::database::PropValue::Multi(vec!["Marianne".into()]));
    person.kind = PropKind::Select;
    assert_eq!(
        cells::toggle_option(&person, &["Ernest".into()], "Marianne"),
        notecraft_core::database::PropValue::Select("Marianne".into())
    );
}

#[test]
fn a_menu_stays_open_while_a_dropdown_inside_it_is_used() {
    let mut h = Harness::builder().build_ui_state(
        |ui, choice: &mut usize| {
            let btn = ui.button("Menu");
            crate::widgets::sticky_popup(&btn, Id::unique("t-menu"), 200.0, |ui| {
                crate::widgets::name_combo(
                    egui::ComboBox::from_id_salt("pick").selected_text(format!("choice {choice}")).show_ui(ui, |ui| {
                        for n in 0..3 {
                            if ui.selectable_label(*choice == n, format!("option {n}")).clicked() {
                                *choice = n;
                            }
                        }
                    }),
                    "pick",
                );
            });
        },
        0usize,
    );
    h.run();
    h.get_by_label("Menu").click();
    h.run();
    for n in [2usize, 1, 2] {
        h.get_by_label("pick").click();
        h.run();
        h.get_by_label(&format!("option {n}")).click();
        h.run();
        assert_eq!(*h.state(), n, "the option is taken");
        assert!(h.query_by_label("pick").is_some(), "the menu is still open after choosing");
    }
}

fn text_value(ws: &Workspace) -> String {
    let d = ws.dbs.values().next().unwrap();
    let p = d.schema.properties.iter().find(|p| p.name == "Field").unwrap();
    d.rows.values().next().unwrap().value(p).display()
}

#[test]
fn a_text_cell_of_a_database_has_the_format_bar_and_takes_a_link() {
    let v = notecraft_core::database::PropValue::Text("docs".into());
    let (mut h, _d) = cell_harness(PropKind::Text, Some(v));
    crate::theme::install_fonts(&h.ctx);
    h.run();
    let field = h.get_by_role(egui::accesskit::Role::MultilineTextInput).rect();
    let pos = egui::pos2(field.min.x + 8.0, field.center().y);
    let button = |pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    };
    let settle = |h: &mut Harness<'static, (Workspace, Vec<DbAction>, String)>| {
        for _ in 0..5 {
            h.step();
        }
    };
    h.event(egui::Event::PointerMoved(pos));
    h.step();
    h.event(button(true));
    h.step();
    h.event(button(false));
    settle(&mut h);
    h.get_by_label("B").click();
    settle(&mut h);
    assert_eq!(text_value(&h.state().0), "**docs**");
    h.get_by_label("Link").click();
    settle(&mut h);
    h.event(egui::Event::Text("example.com".into()));
    h.step();
    h.key_press(egui::Key::Enter);
    settle(&mut h);
    let linked = text_value(&h.state().0);
    assert!(linked.contains("](https://example.com)") && linked.contains("docs"), "{linked}");
    assert!(h.state().1.is_empty(), "no error");
}

#[test]
fn typing_in_a_cell_survives_a_sync_tool_touching_the_file() {
    let (mut h, _d) = cell_harness(PropKind::Text, Some(notecraft_core::database::PropValue::Text("a".into())));
    crate::theme::install_fonts(&h.ctx);
    h.run();
    h.get_by_role(egui::accesskit::Role::MultilineTextInput).focus();
    h.run();
    h.key_press(egui::Key::End);
    h.run();
    for (i, c) in ["b", "c", "d"].iter().enumerate() {
        let file = h.state().0.dbs.values().next().unwrap().rows.values().next().unwrap().path.clone();
        if let Some(file) = file {
            let later = std::time::SystemTime::now() + std::time::Duration::from_secs(60 * (i as u64 + 1));
            std::fs::File::options().write(true).open(file).unwrap().set_modified(later).unwrap();
        }
        h.event(egui::Event::Text((*c).into()));
        h.run();
    }
    assert_eq!(text_value(&h.state().0), "abcd");
    assert!(h.state().0.conflicts.is_empty(), "{:?}", h.state().0.conflicts);
}

#[test]
fn a_table_column_moves_when_its_header_is_dragged() {
    let dir = tempfile::tempdir().unwrap();
    let mut ws = Workspace::open(dir.path().join("w")).unwrap();
    let db = ws.create_database(None, "Crew").unwrap();
    let mut ids = Vec::new();
    for name in ["A", "B", "C"] {
        ids.push(ws.add_property(&db, name, PropKind::Checkbox).unwrap());
    }
    ws.add_row(&db, None, "Row").unwrap();
    // only the title and the three columns, so every header fits the window
    let title = ws.dbs[&db].schema.title_prop().unwrap().id.clone();
    ws.dbs.get_mut(&db).unwrap().schema.views[0].visible = [vec![title], ids].concat();
    let view = ws.dbs[&db].schema.views[0].clone();
    let names = |ws: &Workspace, db: &str| -> Vec<String> {
        let d = &ws.dbs[db];
        d.schema.visible_props(&d.schema.views[0]).iter().map(|p| p.name.clone()).collect()
    };
    let before = names(&ws, &db);
    assert_eq!(before[before.len() - 3..], ["A", "B", "C"]);
    let db_id = db.clone();
    let mut h = Harness::builder().with_accessibility_check(false).allow_missing_glyphs().build_ui_state(
        move |ui, (ws, ui_state, actions): &mut (Workspace, DbUi, Vec<DbAction>)| {
            let pal = Palette::light();
            let view = ws.dbs[&db_id].schema.views[0].clone();
            ui_state.table(ui, ws, &db_id, &view, &pal, Lang::En, actions);
        },
        (ws, DbUi::default(), Vec::new()),
    );
    for _ in 0..3 {
        h.run();
    }
    // the headers are laid out side by side: drag the one of column A over column C
    let widths: Vec<f32> = {
        let d = &h.state().0.dbs[&db];
        d.schema.visible_props(&view).iter().map(|p| cells::col_width(&view, p)).collect()
    };
    let a = before.len() - 3;
    let start: f32 = widths[..a].iter().sum();
    let from = egui::pos2(start + widths[a] / 2.0 + 8.0, 16.0);
    let to = egui::pos2(start + widths[a] + widths[a + 1] + widths[a + 2] * 0.5 + 8.0, 16.0);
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
    let after = names(&h.state().0, &db);
    assert_eq!(after[after.len() - 3..], ["B", "C", "A"], "{after:?}");
}

#[test]
fn cards_are_typed_one_after_the_other_without_leaving_the_board() {
    let dir = tempfile::tempdir().unwrap();
    let mut ws = Workspace::open(dir.path().join("w")).unwrap();
    let db = ws.create_database(None, "T").unwrap();
    let view = View::new("B", ViewKind::Board);
    let pal = Palette::light();
    let (id, v) = (db.clone(), view.clone());
    let mut h = Harness::builder().with_size(Vec2::new(1400.0, 800.0)).build_ui_state(
        move |ui, (dbui, ws, actions): &mut (DbUi, Workspace, Vec<DbAction>)| {
            dbui.board(ui, ws, &id, &v, &pal, Lang::En, actions);
        },
        (DbUi::default(), ws, Vec::new()),
    );
    h.run();
    h.get_all_by_label("+  New").next().unwrap().click();
    h.run();
    for title in ["First card", "Second card"] {
        h.get_all_by_role(egui::accesskit::Role::TextInput).last().unwrap().type_text(title);
        h.run();
        h.key_press(egui::Key::Enter);
        h.run();
    }
    let (_, ws, actions) = h.state();
    let mut titles: Vec<&str> = ws.dbs[&db].rows.values().map(|r| r.meta.title.as_str()).collect();
    titles.sort_unstable();
    assert_eq!(titles, ["First card", "Second card"]);
    assert!(actions.is_empty(), "no page is opened");
}

#[test]
fn a_card_opens_over_the_board_and_a_list_can_be_added() {
    let dir = tempfile::tempdir().unwrap();
    let mut ws = Workspace::open(dir.path().join("w")).unwrap();
    let db = ws.create_database(None, "T").unwrap();
    let rid = ws.add_row(&db, None, "First card").unwrap();
    let view = View::new("B", ViewKind::Board);
    let pal = Palette::light();
    let (id, v) = (db.clone(), view.clone());
    let mut h = Harness::builder().with_size(Vec2::new(1400.0, 900.0)).build_ui_state(
        move |ui, (dbui, ws, actions): &mut (DbUi, Workspace, Vec<DbAction>)| {
            dbui.board(ui, ws, &id, &v, &pal, Lang::En, actions);
        },
        (DbUi::default(), ws, Vec::new()),
    );
    h.run();
    h.get_by_label("First card").click();
    h.run();
    assert!(h.query_by_label("Open the page").is_some(), "the card is open over the board");

    // one click dates the card, on the field the board already has
    h.get_by_label("Due date").click();
    h.run();
    h.get_all_by_label("Today").next().unwrap().click();
    h.run();
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(h.query_by_label("Open the page").is_some(), "Escape only closed the menu");
    let today = jiff::ZonedDateTime::now().date().to_string();
    let d = &h.state().1.dbs[&db];
    let due = d.schema.properties.iter().find(|p| p.kind == notecraft_core::database::PropKind::Date).unwrap();
    assert_eq!(d.rows[&rid].value(due).display(), today);
    h.get_by_label("Mark complete").click();
    h.run();
    let d = &h.state().1.dbs[&db];
    let list = database::group_prop(&d.schema, &view).unwrap();
    assert_eq!(d.rows[&rid].value(list).display(), "Done");
    h.get_by_label("Mark complete").click();
    h.run();
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(h.query_by_label("Open the page").is_none());
    h.get_by_label("+  Add a list").click();
    h.run();
    h.get_all_by_role(egui::accesskit::Role::TextInput).last().unwrap().type_text("Waiting");
    h.run();
    h.key_press(egui::Key::Enter);
    h.run();
    let d = &h.state().1.dbs[&db];
    assert!(d.schema.properties.iter().any(|p| p.option("Waiting").is_some()));
    assert_eq!(d.rows[&rid].meta.title, "First card");
    assert!(h.state().2.is_empty(), "no page is opened");

    // dragging the card onto another column changes its list
    let from = h.get_by_label("First card").rect().center();
    let add = format!("+  {}", crate::i18n::tr(Lang::En, "new_row"));
    let mut adds: Vec<_> = h.get_all_by_label(&add).map(|n| n.rect().center()).collect();
    adds.sort_by(|a, b| a.x.total_cmp(&b.x));
    // the new list stands just before "Done", the last one
    let to = adds[adds.len() - 2];
    h.drag_at(from);
    h.run();
    h.hover_at(to);
    h.run();
    h.drop_at(to);
    h.run();
    let d = &h.state().1.dbs[&db];
    let list = database::group_prop(&d.schema, &view).unwrap();
    assert_eq!(d.rows[&rid].value(list).display(), "Waiting");
}

#[test]
fn a_list_moves_when_its_title_is_dragged() {
    let dir = tempfile::tempdir().unwrap();
    let mut ws = Workspace::open(dir.path().join("w")).unwrap();
    let db = ws.create_database(None, "T").unwrap();
    let view = View::new("B", ViewKind::Board);
    let vid = view.id.clone();
    ws.dbs.get_mut(&db).unwrap().schema.views.push(view);
    let pal = Palette::light();
    let (id, v) = (db.clone(), vid.clone());
    let mut h = Harness::builder().with_size(Vec2::new(1400.0, 900.0)).build_ui_state(
        move |ui, (dbui, ws, actions): &mut (DbUi, Workspace, Vec<DbAction>)| {
            let view = ws.dbs[&id].schema.views.iter().find(|x| x.id == v).unwrap().clone();
            dbui.board(ui, ws, &id, &view, &pal, Lang::En, actions);
        },
        (DbUi::default(), ws, Vec::new()),
    );
    h.run();
    let from = h.get_by_label("List: Done").rect().center();
    let to = h.get_by_label("List: Not started").rect().left_center() + Vec2::new(10.0, 0.0);
    h.drag_at(from);
    h.run();
    h.hover_at(to);
    h.run();
    h.drop_at(to);
    h.run();
    let view = h.state().1.dbs[&db].schema.views.iter().find(|x| x.id == vid).unwrap();
    assert_eq!(view.columns.first().map(String::as_str), Some("Done"));
    assert!(h.get_by_label("List: Done").rect().min.x < h.get_by_label("List: Not started").rect().min.x);
}

#[test]
fn a_list_is_renamed_by_clicking_its_title() {
    let dir = tempfile::tempdir().unwrap();
    let mut ws = Workspace::open(dir.path().join("w")).unwrap();
    let db = ws.create_database(None, "T").unwrap();
    let rid = ws.add_row(&db, None, "First card").unwrap();
    let view = View::new("B", ViewKind::Board);
    let pal = Palette::light();
    let (id, v) = (db.clone(), view.clone());
    let mut h = Harness::builder().with_size(Vec2::new(1400.0, 900.0)).build_ui_state(
        move |ui, (dbui, ws, actions): &mut (DbUi, Workspace, Vec<DbAction>)| {
            dbui.board(ui, ws, &id, &v, &pal, Lang::En, actions);
        },
        (DbUi::default(), ws, Vec::new()),
    );
    h.run();
    h.get_by_label("List: Done").click();
    h.run();
    h.get_all_by_role(egui::accesskit::Role::TextInput).last().unwrap().type_text(" for good");
    h.run();
    h.key_press(egui::Key::Enter);
    h.run();
    assert!(h.query_by_label("List: Done for good").is_some(), "the column carries its new name");
    assert!(h.state().1.dbs[&db].rows.contains_key(&rid));
}

#[test]
fn a_search_narrows_the_board_and_archived_cards_are_put_away() {
    let dir = tempfile::tempdir().unwrap();
    let mut ws = Workspace::open(dir.path().join("w")).unwrap();
    let db = ws.create_database(None, "T").unwrap();
    ws.add_row(&db, None, "Buy bread").unwrap();
    let old = ws.add_row(&db, None, "Old errand").unwrap();
    ws.dbs.get_mut(&db).unwrap().rows.get_mut(&old).unwrap().meta.archived = true;
    let view = View::new("B", ViewKind::Board);
    let pal = Palette::light();
    let (id, v) = (db.clone(), view.clone());
    let mut h = Harness::builder().with_size(Vec2::new(1400.0, 900.0)).build_ui_state(
        move |ui, (dbui, ws, actions): &mut (DbUi, Workspace, Vec<DbAction>)| {
            dbui.board(ui, ws, &id, &v, &pal, Lang::En, actions);
        },
        (DbUi::default(), ws, Vec::new()),
    );
    h.run();
    assert!(h.query_by_label("Buy bread").is_some());
    assert!(h.query_by_label("Old errand").is_none(), "put away");
    h.get_by_label("Archived (1)").click();
    h.run();
    assert!(h.query_by_label("Old errand").is_some());
    assert!(h.query_by_label("Buy bread").is_none());
}

#[test]
fn the_week_and_the_boards_are_shown_beside_today() {
    let dir = tempfile::tempdir().unwrap();
    let mut ws = Workspace::open(dir.path().join("w")).unwrap();
    let db = ws.create_database(None, "Home").unwrap();
    ws.add_row(&db, None, "Paint").unwrap();
    let pal = Palette::light();
    let mut h = Harness::builder().with_size(Vec2::new(1400.0, 900.0)).build_ui_state(
        move |ui, (dbui, ws, actions): &mut (DbUi, Workspace, Vec<DbAction>)| {
            dbui.today_page(ui, ws, &pal, Lang::En, actions);
        },
        (DbUi::default(), ws, Vec::new()),
    );
    h.run();
    h.get_by_label("Week").click();
    h.run();
    assert!(h.query_by_label("No date").is_some());
    // the card and the words on it carry the same name
    assert!(h.query_all_by_label("Paint").next().is_some());
    h.get_by_label("My boards").click();
    h.run();
    assert!(h.query_by_label_contains("1 to do").is_some() || h.query_by_label_contains("Home").is_some());
}

#[test]
fn the_calendar_shows_the_events_of_the_day_beside_the_tasks() {
    use crate::calendar::{Event, Problem};
    let dir = tempfile::tempdir().unwrap();
    let mut ws = Workspace::open(dir.path().join("w")).unwrap();
    let db = ws.create_database(None, "Home").unwrap();
    ws.add_row(&db, None, "Paint").unwrap();
    let today = jiff::ZonedDateTime::now().date();
    let week = super::hub::monday(today, 0);
    let noon = today.at(12, 0, 0, 0).to_zoned_datetime(jiff::tz::TimeZone::system()).unwrap();
    let start = noon.timestamp().as_second();
    let mut dbui = DbUi::default();
    dbui.calendar.put(week, Ok(vec![Event { title: "Lunch".into(), start, end: start + 3600, all_day: false }]));
    let pal = Palette::light();
    let mut h = Harness::builder().with_size(Vec2::new(1400.0, 900.0)).build_ui_state(
        move |ui, (dbui, ws, actions): &mut State| dbui.today_page(ui, ws, &pal, Lang::En, actions),
        (dbui, ws, Vec::new()),
    );
    h.run();
    assert!(h.query_by_label("Lunch").is_some());
    assert!(h.query_by_label("12:00–13:00").is_some());
    h.get_by_label("Week").click();
    h.run();
    assert!(h.query_by_label("12:00  Lunch").is_some());
    h.state_mut().0.calendar.put(week, Err(Problem::Denied));
    h.run();
    assert!(h.query_by_label_contains("No access to the calendar").is_some());
    h.state_mut().0.calendar.set_enabled(false);
    h.run();
    assert!(h.query_by_label("Lunch").is_none());
    assert!(h.query_by_label_contains("No access to the calendar").is_none());
}

type State = (DbUi, Workspace, Vec<DbAction>);

/// A board of its own, driven like in the app.
fn board_harness(cards: &[&str]) -> (Harness<'static, State>, String, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let mut ws = Workspace::open(dir.path().join("w")).unwrap();
    let db = ws.create_database(None, "T").unwrap();
    for title in cards {
        ws.add_row(&db, None, title).unwrap();
    }
    let view = View::new("B", ViewKind::Board);
    let pal = Palette::light();
    let id = db.clone();
    let mut h = Harness::builder().with_size(Vec2::new(1400.0, 900.0)).build_ui_state(
        move |ui, (dbui, ws, actions): &mut State| {
            dbui.board(ui, ws, &id, &view, &pal, Lang::En, actions);
            // `show` draws the note under whatever view it shows
            dbui.undo_ui(ui.ctx(), ws, &pal, Lang::En, actions);
        },
        (DbUi::default(), ws, Vec::new()),
    );
    h.run();
    (h, db, dir)
}

#[test]
fn a_right_click_on_a_card_completes_it_and_can_be_undone() {
    let (mut h, db, _d) = board_harness(&["First card"]);
    h.get_by_label("First card").click_secondary();
    h.run();
    h.get_by_label("Mark complete").click();
    h.run();
    assert_eq!(shown(&h, &db, "First card", "Status"), "Done");
    h.get_by_label("Undo").click();
    h.run();
    assert_eq!(shown(&h, &db, "First card", "Status"), "");
}

#[test]
fn a_removed_list_comes_back_with_its_cards() {
    let (mut h, db, _d) = board_harness(&["First card"]);
    let (_, ws, actions) = h.state_mut();
    let status = ws.dbs[&db].schema.properties.iter().find(|p| p.name == "Status").unwrap().clone();
    let row = ws.dbs.get_mut(&db).unwrap().rows.values_mut().next().unwrap();
    row.set_value(&status, PropValue::Select("Not started".into()));
    crate::dbview::cells::remove_option(ws, &db, &status, "Not started", actions);
    h.run();
    assert_eq!(shown(&h, &db, "First card", "Status"), "");
    h.get_by_label("Undo").click();
    h.run();
    assert_eq!(shown(&h, &db, "First card", "Status"), "Not started");
    let names: Vec<_> = h.state().1.dbs[&db]
        .schema
        .properties
        .iter()
        .find(|p| p.name == "Status")
        .unwrap()
        .options
        .iter()
        .map(|o| o.name.clone())
        .collect();
    assert_eq!(names, ["Not started", "In progress", "Done"]);
}

fn card(h: &Harness<'_, State>, db: &str, title: &str) -> database::Row {
    h.state().1.dbs[db].rows.values().find(|r| r.meta.title == title).unwrap().clone()
}

fn shown(h: &Harness<'_, State>, db: &str, title: &str, prop: &str) -> String {
    let d = &h.state().1.dbs[db];
    let p = d.schema.properties.iter().find(|p| p.name == prop).unwrap();
    card(h, db, title).value(p).display()
}

fn type_and_enter(h: &mut Harness<'_, State>, text: &str) {
    h.get_all_by_role(egui::accesskit::Role::TextInput).last().unwrap().focus();
    h.run();
    h.get_all_by_role(egui::accesskit::Role::TextInput).last().unwrap().type_text(text);
    h.run();
    h.key_press(egui::Key::Enter);
    h.run();
}

#[test]
fn a_new_card_takes_its_day_label_and_priority_from_the_line() {
    let (mut h, db, _d) = board_harness(&[]);
    h.get_all_by_label("+  New").next().unwrap().click();
    h.run();
    type_and_enter(&mut h, "Ring the bank tomorrow 14h #urgent !1");
    let tomorrow = jiff::ZonedDateTime::now().date().tomorrow().unwrap();
    let due = h.state().1.dbs[&db].schema.properties.iter().find(|p| p.kind == PropKind::Date).unwrap().name.clone();
    assert_eq!(shown(&h, &db, "Ring the bank", &due), format!("{tomorrow}T14:00"));
    assert_eq!(shown(&h, &db, "Ring the bank", "Priority"), "High");
    let d = &h.state().1.dbs[&db];
    let labels = d.schema.properties.iter().filter(|p| p.kind == PropKind::MultiSelect);
    assert!(labels.flat_map(|p| &p.options).any(|o| o.name == "urgent"));
    assert!(h.state().2.is_empty());
}

#[test]
fn a_card_is_worked_from_the_keyboard() {
    let (mut h, db, _d) = board_harness(&["First card"]);
    let press = |h: &mut Harness<'static, State>, key| {
        h.key_press(key);
        h.run();
    };
    // the first arrow only picks the card, without changing it
    press(&mut h, egui::Key::ArrowDown);
    press(&mut h, egui::Key::Num2);
    assert_eq!(shown(&h, &db, "First card", "Priority"), "Medium");
    press(&mut h, egui::Key::M);
    let tomorrow = jiff::ZonedDateTime::now().date().tomorrow().unwrap().to_string();
    let due = h.state().1.dbs[&db].schema.properties.iter().find(|p| p.kind == PropKind::Date).unwrap().name.clone();
    assert_eq!(shown(&h, &db, "First card", &due), tomorrow);
    let list = |h: &Harness<'static, State>| {
        let d = &h.state().1.dbs[&db];
        let p = d.schema.properties.iter().find(|p| p.kind == PropKind::Status).unwrap();
        card(h, &db, "First card").value(p).display()
    };
    let before = list(&h);
    h.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::ArrowRight);
    h.run();
    assert_ne!(list(&h), before, "the card went to the next list");
    press(&mut h, egui::Key::Space);
    assert_eq!(list(&h), "Done");
    press(&mut h, egui::Key::Space);
    assert_ne!(list(&h), "Done");
    press(&mut h, egui::Key::Num0);
    assert_eq!(shown(&h, &db, "First card", "Priority"), "");
    press(&mut h, egui::Key::Enter);
    assert!(h.query_by_label("Open the page").is_some(), "Enter opens the card");
    assert!(h.state().2.is_empty());
}

#[test]
fn a_card_is_kept_as_a_template_and_used_again() {
    let (mut h, db, _d) = board_harness(&["Trip"]);
    let rid = card(&h, &db, "Trip").meta.id;
    let ws = &mut h.state_mut().1;
    ws.dbs.get_mut(&db).unwrap().rows.get_mut(&rid).unwrap().blocks.push(notecraft_core::blocks::Block::new(
        notecraft_core::blocks::BlockKind::Todo { checked: true },
        "Passport",
    ));
    h.run();
    h.get_by_label("Trip").click();
    h.run();
    h.get_by_label("More").click();
    h.run();
    h.get_by_label("Save as template").click();
    h.run();
    h.key_press(egui::Key::Escape);
    h.run();
    assert_eq!(h.state().1.dbs[&db].templates.len(), 1);
    assert!(h.state().2.iter().any(|a| matches!(a, DbAction::Note(_))), "said in passing");

    h.get_all_by_label("+  New").next().unwrap().click();
    h.run();
    h.get_by_label("Templates: Trip").click();
    h.run();
    let d = &h.state().1.dbs[&db];
    let trips: Vec<_> = d.rows.values().filter(|r| r.meta.title == "Trip").collect();
    assert_eq!(trips.len(), 2);
    let copy = trips.iter().find(|r| r.meta.id != rid).unwrap();
    assert_eq!(database::checklist(&copy.blocks), Some((0, 1)), "its steps are to do again");
}

#[test]
fn progress_is_set_by_a_click_on_the_bar() {
    let (mut h, db, _d) = board_harness(&["First card"]);
    h.get_by_label("First card").click();
    h.run();
    let bar = h.get_by_label("Progress").rect();
    let at = egui::pos2(bar.left() + bar.width() * 0.5, bar.center().y);
    h.drag_at(at);
    h.run();
    h.drop_at(at);
    h.run();
    assert_eq!(card(&h, &db, "First card").meta.progress, 50);
}

#[test]
fn a_day_is_picked_in_the_small_month_and_a_priority_in_its_menu() {
    let (mut h, db, _d) = board_harness(&["First card"]);
    h.get_by_label("First card").click();
    h.run();
    h.get_by_label("Priority").click();
    h.run();
    h.get_by_label("Low").click();
    h.run();
    assert_eq!(shown(&h, &db, "First card", "Priority"), "Low");
    h.get_by_label("Labels").click();
    h.run();
    // the field of the menu is the one right under its chip
    let chip = h.get_by_label("Labels").rect();
    let field = h
        .get_all_by_role(egui::accesskit::Role::TextInput)
        .filter(|n| n.rect().top() > chip.bottom())
        .min_by(|a, b| a.rect().top().total_cmp(&b.rect().top()))
        .unwrap();
    field.focus();
    h.run();
    h.event(egui::Event::Text("Errand".into()));
    h.run();
    h.key_press(egui::Key::Enter);
    h.run();
    let d = &h.state().1.dbs[&db];
    assert!(d.schema.properties.iter().any(|p| p.option("Errand").is_some()));
}

#[test]
fn a_task_typed_for_another_day_says_where_it_went() {
    let dir = tempfile::tempdir().unwrap();
    let ws = Workspace::open(dir.path().join("w")).unwrap();
    let pal = Palette::light();
    let mut h = Harness::builder().with_size(Vec2::new(1400.0, 900.0)).allow_missing_glyphs().build_ui_state(
        move |ui, (dbui, ws, actions): &mut State| dbui.today_page(ui, ws, &pal, Lang::En, actions),
        (DbUi::default(), ws, Vec::new()),
    );
    h.run();
    type_and_enter(&mut h, "Pay the rent in 3 days");
    assert!(h.query_by_label_contains("Task added to Tasks").is_some());
    type_and_enter(&mut h, "Water the plants !1");
    assert!(h.query_all_by_label_contains("Water the plants").next().is_some());
    let d = h.state().1.dbs.values().next().unwrap();
    assert_eq!(d.rows.len(), 2);
}

#[test]
fn a_completion_is_taken_back_from_the_note_or_with_the_keys() {
    let (mut h, db, _d) = board_harness(&["First card"]);
    let list = |h: &Harness<'static, State>| shown(h, &db, "First card", "Status");
    h.key_press(egui::Key::ArrowDown);
    h.run();
    let before = list(&h);
    h.key_press(egui::Key::Space);
    h.run();
    assert_eq!(list(&h), "Done");
    h.get_by_label("Undo").click();
    h.run();
    assert_eq!(list(&h), before);
    assert!(h.query_by_label("Undo").is_none(), "one step back, once");

    h.key_press(egui::Key::Space);
    h.run();
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run();
    assert_eq!(list(&h), before);
}

#[test]
fn a_card_is_ticked_from_its_corner_and_only_while_pointed_at() {
    let (mut h, db, _d) = board_harness(&["First card"]);
    assert!(h.query_by_label("Mark complete: First card").is_none());
    h.get_by_label("First card").hover();
    h.run();
    h.get_by_label("Mark complete: First card").click();
    h.run();
    assert_eq!(shown(&h, &db, "First card", "Status"), "Done");
    assert!(h.query_by_label("Open the page").is_none(), "the tick does not open the card");
}

#[test]
fn a_repeating_card_stays_one_card_says_when_it_returns_and_can_be_undone() {
    let (mut h, db, _d) = board_harness(&["Water the plants"]);
    let rid = card(&h, &db, "Water the plants").meta.id;
    let ws = &mut h.state_mut().1;
    ws.dbs.get_mut(&db).unwrap().rows.get_mut(&rid).unwrap().meta.repeat = "daily".into();
    h.run();
    h.key_press(egui::Key::ArrowDown);
    h.run();
    h.key_press(egui::Key::Space);
    h.run();
    let live = |h: &Harness<'static, State>| h.state().1.dbs[&db].live_rows().count();
    assert_eq!(live(&h), 1, "no copy among the completed cards");
    assert_eq!(shown(&h, &db, "Water the plants", "Status"), "Not started");
    h.get_by_label_contains("Next: Tomorrow");
    h.get_by_label("Undo").click();
    h.run();
    assert_eq!(live(&h), 1);
    assert_eq!(shown(&h, &db, "Water the plants", "Date"), "");
    assert_eq!(card(&h, &db, "Water the plants").meta.repeat, "daily");
}

#[test]
fn a_card_put_in_the_trash_comes_back() {
    let (mut h, db, _d) = board_harness(&["First card"]);
    h.get_by_label("First card").click();
    h.run();
    h.get_by_label("Move to trash").click();
    h.run();
    assert_eq!(h.state().1.dbs[&db].live_rows().count(), 0);
    h.get_by_label("Undo").click();
    h.run();
    assert_eq!(h.state().1.dbs[&db].live_rows().count(), 1);
    assert!(h.state().2.is_empty());
}

#[test]
fn picked_cards_are_completed_together_and_undone_in_one_step() {
    let (mut h, db, _d) = board_harness(&["One", "Two", "Three"]);
    for title in ["One", "Two"] {
        h.get_by_label(title).click_modifiers(egui::Modifiers::COMMAND);
        h.run();
    }
    h.get_by_label("2 selected");
    h.get_by_label("Mark complete").click();
    h.run();
    assert_eq!(shown(&h, &db, "One", "Status"), "Done");
    assert_eq!(shown(&h, &db, "Two", "Status"), "Done");
    assert_eq!(shown(&h, &db, "Three", "Status"), "");
    h.get_by_label("Undo").click();
    h.run();
    assert_eq!(shown(&h, &db, "One", "Status"), "");
    assert_eq!(shown(&h, &db, "Two", "Status"), "");
}

#[test]
fn another_board_on_the_same_page_leaves_the_picked_cards_alone() {
    let (mut h, db, _d) = board_harness(&["One"]);
    h.get_by_label("One").click_modifiers(egui::Modifiers::COMMAND);
    h.run();
    h.state_mut().0.keep_selected("another board", &[]);
    h.run();
    h.get_by_label("1 selected");
    let id = card(&h, &db, "One").meta.id;
    assert!(h.state().0.is_selected(&db, &id));
}

#[test]
fn shift_click_picks_the_cards_in_between_and_clear_lets_them_go() {
    let (mut h, _db, _d) = board_harness(&["One", "Two", "Three"]);
    h.get_by_label("One").click_modifiers(egui::Modifiers::COMMAND);
    h.run();
    h.get_by_label("Three").click_modifiers(egui::Modifiers::SHIFT);
    h.run();
    h.get_by_label("3 selected");
    h.get_by_label("Clear").click();
    h.run();
    assert!(h.query_by_label("3 selected").is_none());
}

#[test]
fn a_repeat_and_a_duration_are_set_in_the_card_window() {
    let (mut h, db, _d) = board_harness(&["First card"]);
    h.get_by_label("First card").click();
    h.run();
    h.get_by_label("Repeat").click();
    h.run();
    h.get_by_label("weeks").click();
    h.run();
    assert_eq!(card(&h, &db, "First card").meta.repeat, "2w");
    // the chip keeps its name whatever it shows
    h.get_by_label("Repeat").click();
    h.run();
    h.get_by_label("After completion").click();
    h.run();
    assert_eq!(card(&h, &db, "First card").meta.repeat, "after:2w");
    h.get_by_label("Weekdays").click();
    h.run();
    assert_eq!(card(&h, &db, "First card").meta.repeat, "after:weekdays");
    h.get_by_label("Duration").click();
    h.run();
    h.get_by_label("Half day").click();
    h.run();
    assert_eq!(card(&h, &db, "First card").meta.duration, 240);
    assert!(h.query_all_by_label("4 h").next().is_some(), "said on the chip and on the card");
}

#[test]
fn a_rule_ticks_the_steps_of_a_completed_card_and_undo_brings_them_back() {
    let (mut h, db, _d) = board_harness(&["First card"]);
    let (_, ws, _) = h.state_mut();
    let row = ws.dbs.get_mut(&db).unwrap().rows.values_mut().next().unwrap();
    row.blocks = vec![notecraft_core::Block::new(notecraft_core::BlockKind::Todo { checked: false }, "step")];
    let rules = database::BoardRules { tick_steps: true, archive_after: 0 };
    notecraft_core::board_rules::set(ws, &db, rules).unwrap();
    h.run();
    h.get_by_label("First card").click_secondary();
    h.run();
    h.get_by_label("Mark complete").click();
    h.run();
    h.run();
    assert_eq!(database::checklist(&card(&h, &db, "First card").blocks), Some((1, 1)));
    h.get_by_label("Undo").click();
    h.run();
    assert_eq!(database::checklist(&card(&h, &db, "First card").blocks), Some((0, 1)));
    assert!(card(&h, &db, "First card").meta.completed.is_empty());
}

#[test]
fn the_rules_are_turned_on_from_the_menu_of_the_board_view() {
    let dir = tempfile::tempdir().unwrap();
    let mut ws = Workspace::open(dir.path().join("w")).unwrap();
    let db = ws.create_database(None, "T").unwrap();
    ws.dbs.get_mut(&db).unwrap().schema.views = vec![View::new("Board", ViewKind::Board)];
    let pal = Palette::light();
    let id = db.clone();
    let mut h = Harness::builder()
        .allow_missing_glyphs()
        .with_accessibility_check(false)
        .with_size(Vec2::new(1400.0, 900.0))
        .build_ui_state(
            move |ui, (dbui, ws): &mut (DbUi, Workspace)| {
                dbui.show(ui, ws, &id, &pal, Lang::En);
            },
            (DbUi::default(), ws),
        );
    h.run();
    h.get_by_label_contains("Board  ▾").click();
    h.run();
    h.get_by_label("Completing a card ticks all its steps").click();
    h.run();
    h.get_by_label("Archive completed cards").click();
    h.run();
    let rules = h.state().1.dbs[&db].schema.rules;
    assert_eq!((rules.tick_steps, rules.archive_after), (true, 7));
}

#[test]
fn today_and_the_week_add_up_the_expected_time() {
    let dir = tempfile::tempdir().unwrap();
    let mut ws = Workspace::open(dir.path().join("w")).unwrap();
    let mut actions = Vec::new();
    for line in ["Write ~1h30", "Call ~30m"] {
        super::today::add_task(&mut ws, line, "", Lang::En, &mut actions);
    }
    let pal = Palette::light();
    let mut h = Harness::builder().allow_missing_glyphs().with_size(Vec2::new(1400.0, 900.0)).build_ui_state(
        move |ui, (dbui, ws, actions): &mut State| {
            dbui.today_page(ui, ws, &pal, Lang::En, actions);
        },
        (DbUi::default(), ws, actions),
    );
    h.run();
    assert!(h.query_by_label("2 h").is_some(), "the sum of the day");
    h.get_by_label("Week").click();
    h.run();
    assert!(h.query_by_label("2 h").is_some());
}
