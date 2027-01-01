//! The card opened over its board: title, list, fields, description and checklist.

use super::links::{blocks_of, depends_on, depends_prop, set_dependency, waits_for};
use super::*;
use notecraft_core::blocks::{Block, BlockKind};

/// The card currently open, with the texts being typed.
pub(super) struct OpenCard {
    db: String,
    row: String,
    title: String,
    /// `None` when the page holds more than plain text, which only the page editor can change.
    description: Option<String>,
    new_item: String,
}

/// The plain paragraphs of a card, if editing them here cannot lose or move anything.
fn description_of(blocks: &[Block]) -> Option<String> {
    let first_task = blocks.iter().position(|b| matches!(b.kind, BlockKind::Todo { .. })).unwrap_or(blocks.len());
    let (text, rest) = blocks.split_at(first_task);
    let plain = |b: &Block| b.kind == BlockKind::Paragraph && b.depth == 0 && b.color.is_empty();
    let tasks_only = rest.iter().all(|b| matches!(b.kind, BlockKind::Todo { .. }));
    (tasks_only && text.iter().all(plain)).then(|| text.iter().map(|b| b.text.as_str()).collect::<Vec<_>>().join("\n"))
}

/// Replace the leading paragraphs with `text`, keeping the checklist.
fn set_description(blocks: &mut Vec<Block>, text: &str) {
    blocks.retain(|b| matches!(b.kind, BlockKind::Todo { .. }));
    if !text.trim().is_empty() {
        let lines = text.trim_end().split('\n').map(|l| Block::new(BlockKind::Paragraph, l));
        blocks.splice(0..0, lines);
    }
}

fn save(ws: &mut Workspace, db: &str, rid: &str, actions: &mut Vec<DbAction>, f: impl FnOnce(&mut database::Row)) {
    if let Some(row) = ws.dbs.get_mut(db).and_then(|d| d.rows.get_mut(rid)) {
        f(row);
        row.touch();
    }
    if let Err(e) = ws.save_row(db, rid) {
        actions.push(DbAction::Error(e.to_string()));
    }
}

impl DbUi {
    pub(super) fn open_card(&mut self, ws: &Workspace, db: &str, rid: &str) {
        let Some(row) = ws.dbs.get(db).and_then(|d| d.rows.get(rid)) else { return };
        self.card = Some(OpenCard {
            db: db.to_string(),
            row: rid.to_string(),
            title: row.meta.title.clone(),
            description: description_of(&row.blocks),
            new_item: String::new(),
        });
    }

    /// Write what was typed in the title and the description, when it differs from the card.
    fn keep_card_texts(ws: &mut Workspace, card: &OpenCard, actions: &mut Vec<DbAction>) {
        let Some(row) = ws.dbs.get(&card.db).and_then(|d| d.rows.get(&card.row)) else { return };
        if row.meta.locked {
            return;
        }
        let title = card.title.trim();
        let new_title = !title.is_empty() && title != row.meta.title;
        let new_text = card
            .description
            .as_ref()
            .filter(|d| description_of(&row.blocks).is_some_and(|old| old.trim_end() != d.trim_end()));
        if !new_title && new_text.is_none() {
            return;
        }
        let (title, text) = (title.to_string(), new_text.cloned());
        save(ws, &card.db, &card.row, actions, |row| {
            if new_title {
                row.meta.title = title;
            }
            if let Some(text) = text {
                set_description(&mut row.blocks, &text);
            }
        });
    }

    pub(super) fn card_dialog(
        &mut self,
        ctx: &egui::Context,
        ws: &mut Workspace,
        db: &str,
        gprop: &Property,
        pal: &Palette,
        lang: Lang,
        actions: &mut Vec<DbAction>,
    ) {
        if self.card.as_ref().is_none_or(|c| c.db != db) {
            return;
        }
        let Some(mut card) = self.card.take() else { return };
        let Some(row) = ws.dbs.get(db).and_then(|d| d.rows.get(&card.row)) else { return };
        let (rid, locked) = (card.row.clone(), row.meta.locked);
        let props = ws.dbs[db].schema.properties.clone();
        let depends = depends_prop(&ws.dbs[db].schema, db).map(|p| p.id.clone());
        let mut close = false;
        let mut go_to = None;
        let modal = egui::Modal::new(Id::unique("card-dialog")).show(ctx, |ui| {
            ui.set_width(560.0);
            let max = (ui.ctx().content_rect().height() - 140.0).max(240.0);
            egui::ScrollArea::vertical().max_height(max).show(ui, |ui| {
                ui.add_enabled_ui(!locked, |ui| {
                    let r = ui.add(
                        egui::TextEdit::singleline(&mut card.title)
                            .font(FontId::proportional(20.0))
                            .frame(egui::Frame::NONE)
                            .hint_text(RichText::new(tr(lang, "untitled")).color(pal.text_faint))
                            .desired_width(f32::INFINITY),
                    );
                    if r.lost_focus() {
                        Self::keep_card_texts(ws, &card, actions);
                    }
                    ui.add_space(8.0);
                    egui::Grid::new("card-fields").num_columns(2).spacing([16.0, 8.0]).show(ui, |ui| {
                        // the list first, as the column the card sits in
                        let fields = std::iter::once(gprop).chain(props.iter().filter(|p| {
                            p.kind != PropKind::Title && p.id != gprop.id && depends.as_ref() != Some(&p.id)
                        }));
                        for p in fields {
                            ui.label(small(&p.name, pal));
                            cell_editor(ui, ws, db, &rid, p, 320.0, pal, lang, actions, &mut self.new_option);
                            ui.end_row();
                        }
                    });
                    ui.add_space(12.0);
                    ui.label(RichText::new(tr(lang, "card_description")).strong());
                    match &mut card.description {
                        Some(text) => {
                            let r = ui.add(
                                egui::TextEdit::multiline(text)
                                    .hint_text(RichText::new(tr(lang, "card_add_description")).color(pal.text_faint))
                                    .desired_rows(3)
                                    .desired_width(f32::INFINITY),
                            );
                            if r.lost_focus() {
                                Self::keep_card_texts(ws, &card, actions);
                            }
                        }
                        None => {
                            ui.label(small(tr(lang, "card_rich_page"), pal));
                        }
                    }
                    ui.add_space(12.0);
                    self.checklist_ui(ui, ws, &mut card, pal, lang, actions);
                    ui.add_space(12.0);
                    if let Some(other) = links_ui(ui, ws, db, &rid, pal, lang, actions) {
                        go_to = Some(other);
                    }
                });
                ui.add_space(14.0);
                ui.separator();
                ui.horizontal(|ui| {
                    if ui.button(tr(lang, "card_open_page")).clicked() {
                        actions.push(DbAction::Open(DocId::Row(db.to_string(), rid.clone())));
                        close = true;
                    }
                    if ui.add_enabled(!locked, egui::Button::new(tr(lang, "card_duplicate"))).clicked() {
                        Self::keep_card_texts(ws, &card, actions);
                        if let Err(e) = ws.duplicate_row(db, &rid) {
                            actions.push(DbAction::Error(e.to_string()));
                        }
                        close = true;
                    }
                    let delete = egui::Button::new(RichText::new(tr(lang, "card_trash")).color(pal.danger));
                    if ui.add_enabled(!locked, delete).clicked() {
                        if let Err(e) = ws.trash_doc(&DocId::Row(db.to_string(), rid.clone())) {
                            actions.push(DbAction::Error(e.to_string()));
                        }
                        close = true;
                    }
                });
            });
        });
        if close || modal.should_close() {
            if ws.dbs[db].rows.get(&rid).is_some_and(|r| r.meta.trashed.is_none()) {
                Self::keep_card_texts(ws, &card, actions);
            }
        } else if let Some(other) = go_to {
            Self::keep_card_texts(ws, &card, actions);
            self.open_card(ws, db, &other);
        } else {
            self.card = Some(card);
        }
    }

    fn checklist_ui(
        &mut self,
        ui: &mut Ui,
        ws: &mut Workspace,
        card: &mut OpenCard,
        pal: &Palette,
        lang: Lang,
        actions: &mut Vec<DbAction>,
    ) {
        let items: Vec<(usize, bool, String)> = ws.dbs[&card.db].rows[&card.row]
            .blocks
            .iter()
            .enumerate()
            .filter_map(|(i, b)| match b.kind {
                BlockKind::Todo { checked } => Some((i, checked, b.text.clone())),
                _ => None,
            })
            .collect();
        ui.horizontal(|ui| {
            ui.label(RichText::new(tr(lang, "card_checklist")).strong());
            if !items.is_empty() {
                let done = items.iter().filter(|(_, checked, _)| *checked).count();
                ui.label(small(&format!("{done}/{}", items.len()), pal));
            }
        });
        let (mut toggle, mut remove) = (None, None);
        for (i, checked, text) in &items {
            ui.horizontal(|ui| {
                let mut on = *checked;
                if ui.checkbox(&mut on, text.as_str()).changed() {
                    toggle = Some((*i, on));
                }
                if crate::widgets::icon_button(ui, "×", tr(lang, "remove")).clicked() {
                    remove = Some(*i);
                }
            });
        }
        let r = ui.add(
            egui::TextEdit::singleline(&mut card.new_item)
                .hint_text(RichText::new(tr(lang, "card_add_item")).color(pal.text_faint))
                .desired_width(f32::INFINITY),
        );
        let add = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && !card.new_item.trim().is_empty();
        if let Some((i, on)) = toggle {
            save(ws, &card.db, &card.row, actions, |row| row.blocks[i].kind = BlockKind::Todo { checked: on });
        }
        if let Some(i) = remove {
            save(ws, &card.db, &card.row, actions, |row| {
                row.blocks.remove(i);
            });
        }
        if add {
            let text = std::mem::take(&mut card.new_item).trim().to_string();
            save(ws, &card.db, &card.row, actions, |row| {
                row.blocks.push(Block::new(BlockKind::Todo { checked: false }, text));
            });
            r.request_focus();
        }
    }
}

fn title_of(ws: &Workspace, db: &str, rid: &str, lang: Lang) -> String {
    match ws.dbs[db].rows.get(rid) {
        Some(r) if !r.meta.title.is_empty() => r.meta.title.clone(),
        _ => tr(lang, "untitled").to_string(),
    }
}

/// What the card waits for and what waits for it. Returns a linked card to show instead.
fn links_ui(
    ui: &mut Ui,
    ws: &mut Workspace,
    db: &str,
    rid: &str,
    pal: &Palette,
    lang: Lang,
    actions: &mut Vec<DbAction>,
) -> Option<String> {
    let (mut go_to, mut remove, mut add) = (None, None, None);
    ui.label(RichText::new(tr(lang, "card_links")).strong());
    let depends = depends_on(ws, db, rid);
    ui.horizontal_wrapped(|ui| {
        ui.label(small(tr(lang, "card_depends"), pal));
        for other in &depends {
            if ui.link(title_of(ws, db, other, lang)).clicked() {
                go_to = Some(other.clone());
            }
            if crate::widgets::icon_button(ui, "×", tr(lang, "remove")).clicked() {
                remove = Some(other.clone());
            }
        }
        ui.menu_button(format!("+  {}", tr(lang, "card_link")), |ui| {
            let mut others: Vec<(String, String)> = ws.dbs[db]
                .live_rows()
                .map(|r| r.meta.id.clone())
                .filter(|id| id != rid && !depends.contains(id) && !waits_for(ws, db, id, rid))
                .map(|id| (title_of(ws, db, &id, lang), id))
                .collect();
            others.sort_by_key(|(title, _)| title.to_lowercase());
            egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                for (title, id) in others {
                    if ui.button(title).clicked() {
                        add = Some(id);
                        ui.close();
                    }
                }
            });
        });
    });
    let blocks = blocks_of(ws, db, rid);
    if !blocks.is_empty() {
        ui.horizontal_wrapped(|ui| {
            ui.label(small(tr(lang, "card_blocks"), pal));
            for other in &blocks {
                if ui.link(title_of(ws, db, other, lang)).clicked() {
                    go_to = Some(other.clone());
                }
            }
        });
    }
    if let Some(other) = remove {
        set_dependency(ws, db, rid, &other, false, lang, actions);
    }
    if let Some(other) = add {
        set_dependency(ws, db, rid, &other, true, lang, actions);
    }
    go_to
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_plain_page_is_edited_from_the_card() {
        let p = |t: &str| Block::new(BlockKind::Paragraph, t);
        let task = Block::new(BlockKind::Todo { checked: true }, "x");
        let mut blocks = vec![p("a"), p("b"), task.clone()];
        assert_eq!(description_of(&blocks).as_deref(), Some("a\nb"));
        set_description(&mut blocks, "c");
        assert_eq!(blocks.iter().map(|b| b.text.as_str()).collect::<Vec<_>>(), ["c", "x"]);
        assert!(description_of(&[task, p("after")]).is_none());
        assert!(description_of(&[Block::new(BlockKind::Heading(1), "h")]).is_none());
    }
}
