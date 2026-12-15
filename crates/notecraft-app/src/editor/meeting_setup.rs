//! The set-up of a `/meeting` card, kept as small as it can be: one row to record and say how the meeting is
//! held, the participants, and a single line about what stays on this Mac. A few settings sit behind one link.
//! It only draws and reports what was asked.

use super::*;
use crate::meeting::{MeetingAction as Act, View};

type Pal = theme::Palette;

fn faint(ui: &mut Ui, pal: &Pal, text: &str) -> egui::Response {
    ui.label(RichText::new(text).size(12.0).color(pal.text_faint))
}

/// A segmented control (like the one of macOS); the index that was clicked.
fn segmented(ui: &mut Ui, pal: &Pal, items: &[&str], selected: Option<usize>) -> Option<usize> {
    let font = FontId::proportional(12.5);
    let widths: Vec<f32> = items
        .iter()
        .map(|t| ui.painter().layout_no_wrap(t.to_string(), font.clone(), pal.text).size().x + 22.0)
        .collect();
    let total = widths.iter().sum::<f32>() + 4.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(total, 26.0), Sense::hover());
    ui.painter().rect_filled(rect, egui::CornerRadius::same(8), pal.active);
    let mut out = None;
    let mut x = rect.left() + 2.0;
    for (n, t) in items.iter().enumerate() {
        let seg = egui::Rect::from_min_size(egui::pos2(x, rect.top() + 2.0), Vec2::new(widths[n], 22.0));
        let resp = ui.interact(seg, Id::unique(("meeting-segment", items[0], n)), Sense::click());
        let on = selected == Some(n);
        if on {
            ui.painter().rect_filled(seg, egui::CornerRadius::same(6), pal.bg);
            ui.painter().rect_stroke(
                seg,
                egui::CornerRadius::same(6),
                Stroke::new(0.5, pal.border),
                egui::StrokeKind::Inside,
            );
        }
        ui.painter().text(
            seg.center(),
            egui::Align2::CENTER_CENTER,
            *t,
            font.clone(),
            if on { pal.text } else { pal.text_secondary },
        );
        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            out = Some(n);
        }
        x += widths[n];
    }
    out
}

/// A small on/off switch; true when it was clicked.
fn switch(ui: &mut Ui, pal: &Pal, on: bool) -> bool {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(36.0, 20.0), Sense::click());
    let bg = if on { pal.text } else { pal.border };
    ui.painter().rect_filled(rect, egui::CornerRadius::same(10), bg);
    let x = if on { rect.right() - 10.0 } else { rect.left() + 10.0 };
    ui.painter().circle_filled(egui::pos2(x, rect.center().y), 7.5, egui::Color32::WHITE);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// A line of the settings: a label, a short explanation and the switch.
fn setting(ui: &mut Ui, pal: &Pal, label: &str, sub: &str, on: bool) -> bool {
    let mut clicked = false;
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            ui.label(RichText::new(label).size(13.0).color(pal.text));
            faint(ui, pal, sub);
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            clicked = switch(ui, pal, on);
        });
    });
    clicked
}

/// The line about what stays on this Mac.
fn footer_text(lang: crate::i18n::Lang, v: &View) -> String {
    let notes = tr(lang, if v.notes_cloud { "meeting_foot_cloud" } else { "meeting_foot_local" });
    if v.remember_voices {
        format!("{notes} \u{b7} {}", tr(lang, "meeting_foot_voices_on").replace("{n}", &v.book_size.to_string()))
    } else {
        notes.to_string()
    }
}

/// The kind of notes to write: the templates of the person, or the general summary.
fn template_menu(ui: &mut Ui, pal: &Pal, lang: crate::i18n::Lang, v: &View) -> Option<Act> {
    let short = |s: &str, n: usize| -> String {
        if s.chars().count() > n {
            format!("{}\u{2026}", s.chars().take(n - 1).collect::<String>())
        } else {
            s.to_string()
        }
    };
    let mut tpls: Vec<(String, String)> = if v.custom_templates.is_empty() {
        vec![("summary".to_string(), crate::meeting::template_label(lang, "summary").to_string())]
    } else {
        v.custom_templates.clone()
    };
    let cur = tpls
        .iter()
        .find(|(k, _)| *k == v.template)
        .map(|(_, l)| short(l, 40))
        .unwrap_or_else(|| short(crate::meeting::template_label(lang, &v.template), 40));
    tpls.push(("__manage__".to_string(), tr(lang, "meeting_manage_templates").to_string()));
    quiet_menu(ui, pal, &cur, &tpls, &v.template, tr(lang, "meeting_template")).map(|k| {
        if k == "__manage__" {
            Act::ManageTemplates
        } else {
            Act::SetTemplate(k)
        }
    })
}

/// While a file is dragged over the card: say that the participants will be read from it.
pub(super) fn drop_hint(ui: &Ui, pal: &Pal, lang: crate::i18n::Lang, rect: egui::Rect) {
    let ctx = ui.ctx();
    if ctx.input(|i| i.raw.hovered_files.is_empty()) {
        return;
    }
    if !ctx.input(|i| i.pointer.latest_pos()).is_some_and(|p| rect.contains(p)) {
        return;
    }
    let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, Id::unique("meeting-drop-hint")));
    painter.rect_filled(rect, egui::CornerRadius::same(8), pal.accent_soft);
    painter.rect_stroke(
        rect.shrink(1.0),
        egui::CornerRadius::same(8),
        Stroke::new(1.5, pal.accent),
        egui::StrokeKind::Inside,
    );
    painter.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        tr(lang, "meeting_drop_title"),
        FontId::proportional(14.0),
        pal.accent,
    );
    ctx.request_repaint();
}

/// The people listed on the page before the card. The page is read again only when its text changed, so a long
/// page costs one cheap pass over its text per frame and no more.
fn people_on_page(ui: &Ui, bid: u64, blocks: &[Block], i: usize) -> Vec<String> {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for b in &blocks[..i] {
        b.text.hash(&mut h);
    }
    let fingerprint = h.finish();
    let id = Id::unique(("meeting-people", bid));
    if let Some((f, people)) = ui.ctx().data(|d| d.get_temp::<(u64, Vec<String>)>(id)) {
        if f == fingerprint {
            return people;
        }
    }
    let before: String = blocks[..i].iter().map(|b| b.text.as_str()).collect::<Vec<_>>().join("\n");
    let people = notecraft_ai::pipeline::participants_in(&before);
    ui.ctx().data_mut(|d| d.insert_temp(id, (fingerprint, people.clone())));
    people
}

/// The card of a meeting that is not recording.
#[allow(clippy::too_many_arguments)]
pub(super) fn idle(
    ui: &mut Ui,
    pal: &Pal,
    lang: crate::i18n::Lang,
    v: &View,
    blocks: &[Block],
    i: usize,
    bid: u64,
    flags: (bool, bool, bool),
    act: &mut Option<Act>,
) {
    let (has_transcript, has_notes, has_trace) = flags;
    let aid = Id::unique(("meeting-settings", bid));
    let open: bool = ui.ctx().data(|d| d.get_temp(aid)).unwrap_or(false);

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        let label = if has_transcript { tr(lang, "meeting_resume") } else { tr(lang, "meeting_record") };
        let start = egui::Button::new(RichText::new(format!("\u{25cf}  {label}")).size(13.0).color(pal.bg))
            .fill(pal.text)
            .stroke(Stroke::NONE)
            .corner_radius(egui::CornerRadius::same(14))
            .min_size(Vec2::new(0.0, 28.0));
        if ui.add(start).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            *act = Some(Act::Start(bid));
        }
        let kinds = ["auto", "headset", "room", "hybrid"];
        let labels = [tr(lang, "sit_auto"), tr(lang, "seg_call"), tr(lang, "seg_room"), tr(lang, "seg_hybrid")];
        let cur = kinds.iter().position(|k| *k == v.situation).or(Some(0));
        if let Some(n) = segmented(ui, pal, &labels, cur) {
            *act = Some(Act::SetSituation(kinds[n].to_string()));
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let arrow = if open { "\u{2303}" } else { "\u{203a}" };
            let text = format!("{} {arrow}", tr(lang, "meeting_settings"));
            if ui
                .add(egui::Button::new(RichText::new(text).size(12.5).color(pal.text_secondary)).frame(false))
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked()
            {
                ui.ctx().data_mut(|d| d.insert_temp(aid, !open));
            }
        });
    });
    ui.add_space(4.0);
    let help = match v.situation.as_str() {
        "headset" => "sit_help_headset",
        "room" => "sit_help_room",
        "hybrid" => "sit_help_hybrid",
        _ => "sit_help_auto",
    };
    faint(ui, pal, tr(lang, help));

    // the participants: the names of the page; a screenshot of the list is dropped on the card
    ui.add_space(10.0);
    let people = people_on_page(ui, bid, blocks, i);
    // the name being added or renamed: (old name, text, first frame)
    let eid = Id::unique(("people-edit", bid));
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
        faint(ui, pal, tr(lang, "meeting_people"));
        // chips are single widgets, so they wrap to the next line as a whole and never squeeze their text
        const SHOWN: usize = 12;
        for p in people.iter().take(SHOWN) {
            let chip = ui
                .add(
                    egui::Button::new(RichText::new(p).size(12.5).color(pal.text))
                        .fill(pal.bg)
                        .stroke(Stroke::new(1.0, pal.border))
                        .corner_radius(egui::CornerRadius::same(12))
                        .wrap_mode(egui::TextWrapMode::Extend),
                )
                .on_hover_text(tr(lang, "meeting_remove_person"))
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            if chip.clicked() {
                ui.ctx().data_mut(|d| d.insert_temp(eid, Some((Some(p.clone()), p.clone(), true))));
            }
        }
        if people.len() > SHOWN {
            faint(ui, pal, &format!("+{}", people.len() - SHOWN));
        }
        if people.is_empty() {
            return;
        }
        let add = egui::Button::new(RichText::new("+").size(13.0).color(pal.text_secondary))
            .fill(egui::Color32::TRANSPARENT)
            .stroke(Stroke::new(1.0, pal.border))
            .corner_radius(egui::CornerRadius::same(12));
        if ui
            .add(add)
            .on_hover_text(tr(lang, "meeting_add_person"))
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .clicked()
        {
            ui.ctx().data_mut(|d| d.insert_temp(eid, Some((None::<String>, String::new(), true))));
        }
        if crate::widgets::text_link(ui, pal, tr(lang, "meeting_from_capture")).clicked() {
            *act = Some(Act::ReadCapture(bid));
        }
    });
    let editing: Option<(Option<String>, String, bool)> = ui.ctx().data(|d| d.get_temp(eid)).flatten();
    if let Some((orig, mut buf, fresh)) = editing {
        ui.add_space(4.0);
        let mut close = false;
        ui.horizontal(|ui| {
            let field = ui.add(
                egui::TextEdit::singleline(&mut buf).desired_width(190.0).hint_text(tr(lang, "meeting_person_name")),
            );
            if fresh {
                field.request_focus();
            }
            let entered = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if (ui.button(tr(lang, "meeting_person_ok")).clicked() || entered) && !buf.trim().is_empty() {
                *act = Some(Act::SetPerson(bid, orig.clone(), buf.trim().to_string()));
                close = true;
            }
            if let Some(o) = &orig {
                if crate::widgets::text_link(ui, pal, tr(lang, "meeting_person_remove")).clicked() {
                    *act = Some(Act::RemovePerson(bid, o.clone()));
                    close = true;
                }
            }
            if crate::widgets::text_link(ui, pal, tr(lang, "meeting_person_cancel")).clicked()
                || ui.input(|i| i.key_pressed(egui::Key::Escape))
            {
                close = true;
            }
        });
        ui.ctx().data_mut(|d| {
            if close {
                d.insert_temp(eid, None::<(Option<String>, String, bool)>);
            } else {
                d.insert_temp(eid, Some((orig, buf, false)));
            }
        });
    }
    if people.is_empty() {
        // a visible drop target: a dashed frame the screenshot is dropped on (or clicked to choose a file)
        ui.add_space(4.0);
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 46.0), egui::Sense::click());
        let hot = resp.hovered();
        if hot {
            ui.painter().rect_filled(rect, 10.0, pal.accent_soft);
        }
        let stroke = Stroke::new(1.2, if hot { pal.accent } else { pal.text_faint });
        let r = rect.shrink(0.5);
        let pts = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom(), r.left_top()];
        ui.painter().extend(egui::Shape::dashed_line(&pts, stroke, 5.0, 4.0));
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            tr(lang, "meeting_drop_zone"),
            egui::FontId::proportional(12.5),
            if hot { pal.text } else { pal.text_secondary },
        );
        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            *act = Some(Act::ReadCapture(bid));
        }
        if crate::widgets::text_link(ui, pal, tr(lang, "meeting_or_type")).clicked() {
            ui.ctx().data_mut(|d| d.insert_temp(eid, Some((None::<String>, String::new(), true))));
        }
    }

    ui.add_space(10.0);
    ui.horizontal(|ui| {
        faint(ui, pal, &footer_text(lang, v));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if has_transcript
                && crate::widgets::text_link(
                    ui,
                    pal,
                    tr(lang, if has_notes { "meeting_rewrite_notes" } else { "meeting_write_notes" }),
                )
                .clicked()
            {
                *act = Some(Act::Notes(bid));
            }
            if let Some(a) = template_menu(ui, pal, lang, v) {
                *act = Some(a);
            }
        });
    });

    if open {
        settings(ui, pal, lang, v, &blocks[i].key, bid, (has_notes, has_trace), act);
    }
}

/// The few settings that matter, behind one link.
#[allow(clippy::too_many_arguments)]
fn settings(
    ui: &mut Ui,
    pal: &Pal,
    lang: crate::i18n::Lang,
    v: &View,
    key: &str,
    bid: u64,
    flags: (bool, bool),
    act: &mut Option<Act>,
) {
    let (has_notes, has_trace) = flags;
    ui.add_space(6.0);
    ui.separator();
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new(tr(lang, "meeting_adv_lang")).size(13.0).color(pal.text));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let kinds = ["auto", "fr", "en"];
            let cur = kinds.iter().position(|k| *k == v.language);
            if let Some(n) = segmented(ui, pal, &["Auto", "FR", "EN"], cur) {
                *act = Some(Act::SetLanguage(kinds[n].to_string()));
            }
        });
    });
    ui.add_space(6.0);
    if v.source != "system" {
        ui.horizontal(|ui| {
            ui.label(RichText::new(tr(lang, "meeting_microphone")).size(13.0).color(pal.text));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let default_label = match &v.default_mic {
                    Some(d) => format!("{} ({d})", tr(lang, "meeting_mic_default")),
                    None => tr(lang, "meeting_mic_default").to_string(),
                };
                let mut items: Vec<(String, String)> = vec![(String::new(), default_label)];
                items.extend(v.mics.iter().map(|m| (m.clone(), m.clone())));
                let cur = items.iter().find(|(k, _)| *k == v.microphone).map_or_else(String::new, |(_, l)| {
                    if l.chars().count() > 30 {
                        format!("{}\u{2026}", l.chars().take(29).collect::<String>())
                    } else {
                        l.clone()
                    }
                });
                if let Some(m) = quiet_menu(ui, pal, &cur, &items, &v.microphone, tr(lang, "meeting_microphone")) {
                    *act = Some(Act::SetMicrophone(m));
                }
            });
        });
        ui.add_space(6.0);
    }
    if setting(ui, pal, tr(lang, "meeting_adv_voices"), tr(lang, "meeting_adv_voices_sub"), v.remember_voices) {
        *act = Some(Act::Toggle("remember_voices"));
    }
    ui.add_space(6.0);
    if setting(ui, pal, tr(lang, "meeting_adv_autonotes"), tr(lang, "meeting_adv_autonotes_sub"), v.auto_notes) {
        *act = Some(Act::Toggle("auto_notes"));
    }
    ui.add_space(6.0);
    ui.horizontal_wrapped(|ui| {
        use crate::widgets::text_link;
        if let Some((mode, engine)) = crate::meeting::notes_author(key).filter(|_| has_notes) {
            let local = mode == "local";
            faint(
                ui,
                pal,
                &format!(
                    "{} {} \u{b7} {engine}",
                    tr(lang, "meeting_notes_by"),
                    tr(lang, if local { "meeting_mode_local" } else { "meeting_mode_cloud" })
                ),
            );
            if text_link(ui, pal, tr(lang, if local { "meeting_rewrite_cloud" } else { "meeting_rewrite_local" }))
                .clicked()
            {
                *act = Some(Act::NotesWith(bid, if local { "cloud" } else { "local" }.to_string()));
            }
        }
        if has_trace && text_link(ui, pal, tr(lang, "meeting_diagnostic")).clicked() {
            *act = Some(Act::Diagnostic(bid));
        }
        if text_link(ui, pal, tr(lang, "meeting_reset")).clicked() {
            *act = Some(Act::ResetSettings);
        }
    });
}

/// Under the bubbles of a meeting being recorded: the stop button and what stays on this Mac.
pub(super) fn live_tail(ui: &mut Ui, pal: &Pal, lang: crate::i18n::Lang, v: &View, act: &mut Option<Act>) {
    ui.add_space(10.0);
    ui.horizontal(|ui| {
        let stop = egui::Button::new(RichText::new(tr(lang, "meeting_stop")).size(13.0).color(egui::Color32::WHITE))
            .fill(pal.danger)
            .stroke(Stroke::NONE)
            .corner_radius(egui::CornerRadius::same(14))
            .min_size(Vec2::new(0.0, 28.0));
        if ui.add(stop).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            *act = Some(Act::Stop);
        }
        ui.add_space(6.0);
        faint(ui, pal, &footer_text(lang, v));
    });
}

pub(super) fn live_caption(ui: &mut Ui, pal: &Pal, lang: crate::i18n::Lang, heard: usize, total: usize) {
    let text = tr(lang, "meeting_live_people").replace("{a}", &heard.to_string()).replace("{b}", &total.to_string());
    faint(ui, pal, &text);
}
