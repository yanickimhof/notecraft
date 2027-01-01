//! Tags in the window: chips under a page title, the sidebar list and the page of a tag.

use crate::app::{NcApp, Target};
use crate::i18n::tr;
use crate::theme;
use eframe::egui::{self, Id, Key, RichText, Sense, Ui, Vec2};
use notecraft_core::{tags, DocId};

/// Tags shown in the sidebar before "All tags".
const SIDEBAR_TAGS: usize = 8;
const GUTTER: f32 = 46.0;

/// What the tag page shows.
#[derive(Debug, Default, Clone)]
pub struct TagView {
    /// Selected tags (pages must carry all of them); empty = the list of every tag.
    pub selected: Vec<String>,
    /// New name being typed for the selected tag.
    rename: Option<String>,
}

fn pill(ui: &mut Ui, text: RichText, on: bool, pal: &theme::Palette) -> egui::Response {
    ui.add(
        egui::Button::new(text.size(13.0))
            .corner_radius(crate::theme::RADIUS)
            .min_size(Vec2::new(0.0, 24.0))
            .fill(if on { pal.hover } else { egui::Color32::TRANSPARENT })
            .stroke(egui::Stroke::new(1.0, if on { pal.text } else { pal.border })),
    )
}

impl NcApp {
    pub fn open_tag(&mut self, tag: Option<&str>) {
        self.flush_save();
        self.today_open = false;
        self.tag_view = Some(TagView { selected: tag.map(str::to_string).into_iter().collect(), rename: None });
    }

    fn save_tags(&mut self, id: &str, list: Vec<String>) {
        self.flush_save();
        if let Some(Err(e)) = self.ws.as_mut().map(|w| w.set_tags(id, &list)) {
            self.notify(e.to_string());
        }
        self.snapshot_base();
    }

    fn rename_tag(&mut self, old: &str, new: &str) {
        let lang = self.prefs.lang;
        self.flush_save();
        match self.ws.as_mut().map(|w| w.rename_tag(old, new)) {
            Some(Ok(n)) if n > 0 => {
                if let (Some(v), Some(new)) = (self.tag_view.as_mut(), tags::normalize(new)) {
                    v.selected = vec![new];
                }
                self.notify(format!("{} ({n})", tr(lang, "tag_renamed")));
            }
            Some(Err(e)) => self.notify(e.to_string()),
            _ => {}
        }
        self.snapshot_base();
    }

    /// The tags of a page, under its title, with "+ Tag".
    pub(crate) fn tag_chips_ui(&mut self, ui: &mut Ui, id: &str) {
        let pal = self.pal;
        let lang = self.prefs.lang;
        let Some(ws) = self.ws.as_ref() else { return };
        let Some(page) = ws.pages.get(id) else { return };
        let mine = page.meta.tags.clone();
        let locked = ws.is_locked(&DocId::Page(id.to_string()));
        if locked && mine.is_empty() {
            return;
        }
        let all = ws.all_tags();
        let mut open = None;
        let mut new_list = None;
        ui.horizontal(|ui| {
            ui.add_space(GUTTER);
            ui.horizontal_wrapped(|ui| {
                for t in &mine {
                    let r = pill(ui, RichText::new(t).color(pal.text), false, &pal);
                    if r.clicked() {
                        open = Some(t.clone());
                    }
                    if !locked {
                        r.context_menu(|ui| {
                            if ui.button(tr(lang, "tag_remove")).clicked() {
                                new_list = Some(mine.iter().filter(|x| *x != t).cloned().collect::<Vec<_>>());
                                ui.close();
                            }
                        });
                    }
                }
                if locked {
                    return;
                }
                let add = ui.add(
                    egui::Button::new(RichText::new("+ Tag").size(13.0).color(pal.text_faint))
                        .corner_radius(crate::theme::RADIUS)
                        .frame_when_inactive(false),
                );
                egui::Popup::menu(&add)
                    .id(Id::unique(("tag-add", id)))
                    .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                    .show(|ui| {
                        ui.set_width(230.0);
                        let field = Id::unique("tag-add-text");
                        let mut typed: String = ui.data_mut(|d| d.get_temp(field).unwrap_or_default());
                        let r = ui.add(
                            egui::TextEdit::singleline(&mut typed)
                                .hint_text(tr(lang, "tag_name"))
                                .desired_width(f32::INFINITY),
                        );
                        let mut pick = None;
                        if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                            pick = tags::normalize(&typed);
                        } else if !r.has_focus() && typed.is_empty() {
                            r.request_focus();
                        }
                        let wanted = tags::normalize(&typed).unwrap_or_default();
                        for (name, n) in all.iter().filter(|(t, _)| !mine.contains(t) && t.contains(&wanted)).take(8) {
                            ui.horizontal(|ui| {
                                if ui.button(name).clicked() {
                                    pick = Some(name.clone());
                                }
                                ui.label(RichText::new(n.to_string()).size(12.0).color(pal.text_faint));
                            });
                        }
                        if let Some(tag) = pick {
                            typed.clear();
                            let mut list = mine.clone();
                            list.push(tag);
                            new_list = Some(list);
                            ui.close();
                        }
                        ui.data_mut(|d| d.insert_temp(field, typed));
                    });
            });
        });
        ui.add_space(6.0);
        if let Some(list) = new_list {
            self.save_tags(id, list);
        }
        if let Some(t) = open {
            self.open_tag(Some(&t));
        }
    }

    /// The "Tags" list of the sidebar.
    pub(crate) fn sidebar_tags_ui(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let lang = self.prefs.lang;
        let all = self.ws.as_ref().map(|w| w.all_tags()).unwrap_or_default();
        if all.is_empty() {
            return;
        }
        ui.add_space(10.0);
        let label = format!("{} ({})", tr(lang, "tags"), all.len());
        let (open, _) = crate::sidebar::section_toggle(ui, &pal, &label, "tags", false);
        if !open {
            return;
        }
        let selected = self.tag_view.as_ref().map(|v| v.selected.clone()).unwrap_or_default();
        let mut pick = None;
        for (name, n) in all.iter().take(SIDEBAR_TAGS) {
            let (rect, r) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 26.0), Sense::click());
            crate::widgets::a11y(&r, name);
            if r.hovered() || selected.contains(name) {
                ui.painter().rect_filled(rect, egui::CornerRadius::same(6), pal.hover);
            }
            let font = egui::FontId::proportional(14.0);
            let at = egui::pos2(rect.min.x + 18.0, rect.center().y);
            ui.painter().text(at, egui::Align2::LEFT_CENTER, name, font, pal.text_secondary);
            let at = egui::pos2(rect.max.x - 10.0, rect.center().y);
            let font = egui::FontId::proportional(12.0);
            ui.painter().text(at, egui::Align2::RIGHT_CENTER, n.to_string(), font, pal.text_faint);
            if r.clicked() {
                pick = Some(Some(name.clone()));
            }
        }
        if all.len() > SIDEBAR_TAGS && crate::widgets::text_link(ui, &pal, tr(lang, "tags_all")).clicked() {
            pick = Some(None);
        }
        if let Some(t) = pick {
            self.open_tag(t.as_deref());
        }
    }

    /// The page of one or several tags (or of all tags), in place of the open page.
    pub(crate) fn tag_page_ui(&mut self, ui: &mut Ui) {
        let pal = self.pal;
        let lang = self.prefs.lang;
        let Some(view) = self.tag_view.clone() else { return };
        let Some(ws) = self.ws.as_ref() else { return };
        let selected = view.selected;
        let mut rename = view.rename;
        let mut renamed = None;
        let found = if selected.is_empty() { Vec::new() } else { ws.pages_tagged(&selected) };
        // tags that would narrow the list further, and those already chosen
        let mut narrow: Vec<String> = selected.clone();
        for p in &found {
            for t in &p.tags {
                if !narrow.contains(t) {
                    narrow.push(t.clone());
                }
            }
        }
        let all = if selected.is_empty() { ws.all_tags() } else { Vec::new() };
        let mut toggle = None;
        let mut go = None;
        let mut close = false;
        egui::ScrollArea::vertical().id_salt("tag-page").auto_shrink([false, false]).show(ui, |ui| {
            let avail = ui.available_width();
            let col = (avail - 96.0).clamp(320.0, theme::PAGE_MAX_WIDTH);
            ui.add_space(52.0);
            ui.horizontal_top(|ui| {
                ui.add_space(((avail - col) / 2.0).max(16.0));
                ui.vertical(|ui| {
                    ui.set_width(col);
                    if crate::widgets::text_link(ui, &pal, tr(lang, "tags_back")).clicked() {
                        close = true;
                    }
                    let title = if selected.is_empty() { tr(lang, "tags").to_string() } else { selected.join(" + ") };
                    ui.label(RichText::new(title).size(38.0).color(pal.text));
                    ui.add_space(4.0);
                    if selected.is_empty() {
                        ui.horizontal_wrapped(|ui| {
                            for (name, n) in &all {
                                let text = RichText::new(format!("{name}  {n}")).color(pal.text);
                                if pill(ui, text, false, &pal).clicked() {
                                    toggle = Some(name.clone());
                                }
                            }
                        });
                        return;
                    }
                    let count = format!("{} {}", found.len(), tr(lang, "tags_pages"));
                    ui.label(RichText::new(count).color(pal.text_secondary));
                    if let [only] = selected.as_slice() {
                        match rename.as_mut() {
                            None => {
                                if crate::widgets::text_link(ui, &pal, tr(lang, "tag_rename")).clicked() {
                                    rename = Some(only.clone());
                                }
                            }
                            Some(typed) => {
                                let r = ui.add(
                                    egui::TextEdit::singleline(typed)
                                        .hint_text(tr(lang, "tag_name"))
                                        .desired_width(220.0),
                                );
                                if r.lost_focus() {
                                    if ui.input(|i| i.key_pressed(Key::Enter)) {
                                        renamed = Some((only.clone(), typed.clone()));
                                    }
                                    rename = None;
                                } else {
                                    r.request_focus();
                                }
                            }
                        }
                    }
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        for t in &narrow {
                            if pill(ui, RichText::new(t).color(pal.text), selected.contains(t), &pal).clicked() {
                                toggle = Some(t.clone());
                            }
                        }
                    });
                    ui.add_space(10.0);
                    ui.separator();
                    for p in &found {
                        let icon = if p.icon.chars().count() <= 2 { p.icon.as_str() } else { "" };
                        let name = if p.title.is_empty() { tr(lang, "untitled") } else { &p.title };
                        let r = ui.add(
                            egui::Button::new(RichText::new(format!("{icon} {name}").trim()).color(pal.text))
                                .frame_when_inactive(false)
                                .min_size(Vec2::new(col, 28.0))
                                .right_text(RichText::new(&p.path).size(12.0).color(pal.text_faint)),
                        );
                        if r.on_hover_text(p.tags.join(" · ")).clicked() {
                            go = Some(p.id.clone());
                        }
                    }
                });
            });
            ui.add_space(120.0);
        });
        if let Some(v) = self.tag_view.as_mut() {
            v.rename = rename;
        }
        if let Some((old, new)) = renamed {
            self.rename_tag(&old, &new);
        }
        if let Some(t) = toggle {
            let v = self.tag_view.get_or_insert_with(TagView::default);
            v.rename = None;
            match v.selected.iter().position(|x| *x == t) {
                Some(i) => {
                    v.selected.remove(i);
                }
                None => v.selected.push(t),
            }
        }
        if close {
            self.tag_view = None;
        }
        if let Some(id) = go {
            self.tag_view = None;
            self.navigate(Target::Doc(DocId::Page(id)));
        }
    }
}
