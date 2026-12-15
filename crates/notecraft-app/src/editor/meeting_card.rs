//! The card of a `/meeting` block: record button, source / language / microphone / template menus,
//! live state, speakers, errors. It only draws and reports what was asked (`Action::Meeting`).

use super::*;

/// Draws the card of the meeting block `i` and queues what the user asked on `out`.
pub(super) fn meeting_card(
    ui: &mut Ui,
    blocks: &mut [Block],
    i: usize,
    width: f32,
    env: &Env,
    out: &mut Output,
) -> egui::Response {
    let pal = env.pal;
    let bid = blocks[i].id;
    let lang = env.lang;
    let v = env.meeting;
    let loc = crate::meeting::locate(blocks, i);
    let (has_transcript, has_notes) = (loc.transcript.is_some(), !loc.notes.is_empty());
    // the block was recorded with a version that keeps a trace
    let has_trace = !blocks[i].key.is_empty();
    let recording_here = v.recording.filter(|r| r.0 == bid);
    let finishing_here = v.finishing == Some(bid);
    let writing_here = v.writing.as_ref().filter(|w| w.0 == bid).map(|w| w.1.clone());
    let other_busy = (v.recording.is_some() && recording_here.is_none())
        || (v.finishing.is_some() && !finishing_here)
        || (v.writing.is_some() && writing_here.is_none());
    let mut act: Option<crate::meeting::MeetingAction> = None;
    let r = egui::Frame::NONE
        .fill(pal.callout_bg)
        .stroke(Stroke::new(1.0, pal.border))
        .corner_radius(egui::CornerRadius::same(8))
        .inner_margin(egui::Margin::symmetric(14, 12))
        .show(ui, |ui| {
            ui.vertical(|ui| {
                ui.set_width(width - 30.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("🎙").size(18.0));
                    let te = egui::TextEdit::singleline(&mut blocks[i].text)
                        .hint_text(tr(lang, "meeting_title_hint"))
                        .frame(egui::Frame::NONE)
                        .font(FontId::proportional(16.0))
                        .desired_width(ui.available_width());
                    if ui.add(te).changed() {
                        out.changed = true;
                    }
                });
                ui.add_space(6.0);
                if let Some((_, level, elapsed, ready)) = recording_here {
                    ui.horizontal(|ui| {
                        let (dot, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
                        ui.painter().circle_filled(dot.center(), 5.0, pal.danger);
                        ui.label(RichText::new(crate::meeting::clock(elapsed)).monospace().color(pal.text));
                        let (bar, _) = ui.allocate_exact_size(Vec2::new(90.0, 6.0), Sense::hover());
                        ui.painter().rect_filled(bar, egui::CornerRadius::same(3), pal.border);
                        let mut fill = bar;
                        fill.set_width(bar.width() * (level * 6.0).clamp(0.0, 1.0));
                        ui.painter().rect_filled(fill, egui::CornerRadius::same(3), pal.accent);
                        if !ready {
                            ui.label(RichText::new(tr(lang, "meeting_loading_model")).size(12.0).color(pal.text_faint));
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if let Some(k) = situation_menu(ui, pal, lang, &v.situation) {
                                act = Some(crate::meeting::MeetingAction::SetSituation(k));
                            }
                        });
                    });
                    ui.label(RichText::new(tr(lang, "meeting_live_hint")).size(12.0).color(pal.text_faint));
                    live_voices(ui, pal, lang, v, bid, &mut act);
                    super::meeting_setup::live_tail(ui, pal, lang, v, &mut act);
                } else if finishing_here {
                    ui.horizontal(|ui| {
                        ui.add(egui::Spinner::new().size(14.0));
                        ui.label(RichText::new(tr(lang, "meeting_finishing")).color(pal.text_secondary));
                    });
                } else if let Some(engine) = &writing_here {
                    ui.horizontal(|ui| {
                        ui.add(egui::Spinner::new().size(14.0));
                        ui.label(
                            RichText::new(format!("{} {engine}…", tr(lang, "meeting_writing")))
                                .color(pal.text_secondary),
                        );
                    });
                } else if let Some((name, frac)) = &v.download {
                    ui.label(
                        RichText::new(format!("{} {name}", tr(lang, "meeting_downloading")))
                            .size(12.5)
                            .color(pal.text_secondary),
                    );
                    ui.horizontal(|ui| {
                        ui.add(egui::ProgressBar::new(*frac).desired_width(220.0).desired_height(6.0));
                        ui.label(RichText::new(format!("{:.0}%", frac * 100.0)).size(12.0).color(pal.text_faint));
                        if crate::widgets::text_link(ui, pal, tr(lang, "cancel")).clicked() {
                            act = Some(crate::meeting::MeetingAction::CancelDownload);
                        }
                    });
                } else if !v.model_ready {
                    ui.label(
                        RichText::new(format!(
                            "{} ({}, {} MB).",
                            tr(lang, "meeting_need_model_card"),
                            v.model_label,
                            v.model_mb
                        ))
                        .color(pal.text_secondary),
                    );
                    ui.add_space(4.0);
                    if ui.button(tr(lang, "meeting_download_start")).clicked() {
                        act = Some(crate::meeting::MeetingAction::Start(bid));
                    }
                } else if other_busy {
                    ui.label(RichText::new(tr(lang, "meeting_busy")).color(pal.text_faint));
                } else {
                    super::meeting_setup::idle(
                        ui,
                        pal,
                        lang,
                        v,
                        &*blocks,
                        i,
                        bid,
                        (has_transcript, has_notes, has_trace),
                        &mut act,
                    );
                }
                if let (Some(j), true) =
                    (loc.transcript, recording_here.is_none() && !finishing_here && writing_here.is_none())
                {
                    let names = crate::meeting::speakers(blocks, j);
                    if !names.is_empty() {
                        // (name being renamed, text typed so far, the box still has to take the focus)
                        let sid = Id::unique(("rename-speaker", bid));
                        let mut editing: Option<(String, String, bool)> = ui.ctx().data(|d| d.get_temp(sid));
                        ui.add_space(2.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            ui.label(RichText::new(tr(lang, "speakers")).size(12.0).color(pal.text_faint));
                            for name in &names {
                                let mine = editing.as_ref().is_some_and(|e| &e.0 == name);
                                if mine {
                                    let (_, buf, fresh) = editing.as_mut().expect("checked");
                                    let r = ui.add(
                                        egui::TextEdit::singleline(buf)
                                            .desired_width(140.0)
                                            .font(egui::FontId::proportional(12.5)),
                                    );
                                    if std::mem::take(fresh) {
                                        r.request_focus();
                                    }
                                    let enter = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                                    let escape = ui.input(|i| i.key_pressed(Key::Escape));
                                    if enter {
                                        let (old, new, _) = editing.take().expect("checked");
                                        act = Some(crate::meeting::MeetingAction::RenameSpeaker(bid, old, new));
                                    } else if escape || r.lost_focus() {
                                        editing = None;
                                    }
                                } else {
                                    let chip = egui::Button::new(RichText::new(name).size(12.5).color(pal.accent))
                                        .stroke(egui::Stroke::NONE);
                                    let r = ui
                                        .add(chip)
                                        .on_hover_text(tr(lang, "rename_speaker_hint"))
                                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                                    if r.clicked() {
                                        editing = Some((name.clone(), name.clone(), true));
                                    }
                                    // right click: merge this speaker into another one (a voice split in two)
                                    if names.len() > 1 {
                                        r.context_menu(|ui| {
                                            for other in names.iter().filter(|n| *n != name) {
                                                if ui
                                                    .button(format!("{} {other}", tr(lang, "merge_speaker_into")))
                                                    .clicked()
                                                {
                                                    act = Some(crate::meeting::MeetingAction::RenameSpeaker(
                                                        bid,
                                                        name.clone(),
                                                        other.clone(),
                                                    ));
                                                    ui.close();
                                                }
                                            }
                                        });
                                    }
                                }
                            }
                        });
                        // real names guessed from the transcript ("I'm Thomas"), each confirmed with a click
                        let guesses = crate::meeting::name_suggestions(blocks, bid, j);
                        if !guesses.is_empty() && editing.is_none() {
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing.x = 8.0;
                                ui.label(RichText::new(tr(lang, "meeting_suggest")).size(12.0).color(pal.text_faint));
                                for (who, name) in guesses {
                                    let chip = egui::Button::new(
                                        RichText::new(format!("{who} \u{2192} {name}")).size(12.5).color(pal.accent),
                                    )
                                    .stroke(egui::Stroke::NONE);
                                    if ui.add(chip).on_hover_text(tr(lang, "meeting_suggest_hint")).clicked() {
                                        act = Some(crate::meeting::MeetingAction::RenameSpeaker(bid, who, name));
                                    }
                                }
                            });
                        }
                        ui.ctx().data_mut(|d| match editing {
                            Some(e) => {
                                d.insert_temp(sid, e);
                            }
                            None => d.remove::<(String, String, bool)>(sid),
                        });
                    }
                }
                if let Some(e) = &v.error {
                    ui.add_space(4.0);
                    ui.label(RichText::new(e).size(12.0).color(pal.danger));
                    if v.mic_help && crate::widgets::text_link(ui, pal, tr(lang, "meeting_open_mic_settings")).clicked()
                    {
                        act = Some(crate::meeting::MeetingAction::OpenMicSettings);
                    }
                    if let Some(bad) = &v.silent_device {
                        let others: Vec<&String> = v.mics.iter().filter(|m| *m != bad).collect();
                        if !others.is_empty() {
                            ui.add_space(2.0);
                            ui.horizontal_wrapped(|ui| {
                                ui.label(RichText::new(tr(lang, "meeting_try_mic")).color(pal.text_secondary));
                                for m in others {
                                    if crate::widgets::text_link(ui, pal, m).clicked() {
                                        act = Some(crate::meeting::MeetingAction::UseMicrophone(m.clone(), bid));
                                    }
                                }
                            });
                        }
                    }
                    if v.audio_help
                        && crate::widgets::text_link(ui, pal, tr(lang, "meeting_open_audio_settings")).clicked()
                    {
                        act = Some(crate::meeting::MeetingAction::OpenAudioSettings);
                    }
                }
            });
        });
    // an image dropped on the card is read for the names of the participants (see `handle_dropped_files`)
    super::meeting_setup::drop_hint(ui, pal, lang, r.response.rect);
    let ctx = ui.ctx().clone();
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|d| d.insert_temp(Id::unique("meeting-card-rect"), (bid, r.response.rect, pass)));
    let dropped: Option<(u64, std::path::PathBuf)> =
        ctx.data_mut(|d| d.remove_temp(Id::unique("meeting-capture-drop")));
    if let Some((b, path)) = dropped {
        if b == bid && act.is_none() {
            act = Some(crate::meeting::MeetingAction::ReadCaptureFile(bid, path));
        }
    }
    if let Some(a) = act {
        out.actions.push(Action::Meeting(a));
    }
    r.response
}

const SITUATIONS: [(&str, &str); 4] =
    [("auto", "sit_auto"), ("headset", "sit_headset"), ("room", "sit_room"), ("hybrid", "sit_hybrid")];

/// The menu that says how the meeting is held (a video call, a room, or both); also while recording.
fn situation_menu(ui: &mut Ui, pal: &theme::Palette, lang: crate::i18n::Lang, current: &str) -> Option<String> {
    let items: Vec<(String, String)> =
        SITUATIONS.iter().map(|(k, t)| (k.to_string(), tr(lang, t).to_string())).collect();
    let cur =
        items.iter().find(|(k, _)| k == current).map_or_else(|| tr(lang, "sit_auto").to_string(), |(_, l)| l.clone());
    quiet_menu(ui, pal, &cur, &items, current, tr(lang, "meeting_situation"))
}

/// One bubble per person of the meeting being recorded: lit while their voice is heard, a click names a voice
/// that is still "Speaker N", and the names offered (voice book, what people said) are one click away.
fn live_voices(
    ui: &mut Ui,
    pal: &theme::Palette,
    lang: crate::i18n::Lang,
    v: &crate::meeting::View,
    bid: u64,
    act: &mut Option<crate::meeting::MeetingAction>,
) {
    ui.add_space(8.0);
    let heard = v.bubbles.iter().filter(|b| b.kind != 0).count();
    super::meeting_setup::live_caption(ui, pal, lang, heard, v.bubbles.len());
    if v.bubbles.is_empty() {
        return;
    }
    ui.add_space(8.0);
    let sid = Id::unique(("name-voice", bid));
    let mut editing: Option<(String, String, bool)> = ui.ctx().data(|d| d.get_temp(sid));
    let blue = egui::Color32::from_rgb(10, 100, 214);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(10.0, 8.0);
        for b in &v.bubbles {
            ui.allocate_ui(Vec2::new(66.0, 62.0), |ui| {
                ui.vertical_centered(|ui| {
                    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(40.0), Sense::click());
                    let stroke = if b.speaking {
                        Stroke::new(3.0, blue)
                    } else {
                        match b.kind {
                            0 => Stroke::new(1.0, pal.border),
                            1 => Stroke::new(1.5, pal.text_faint),
                            _ => Stroke::new(1.5, pal.accent),
                        }
                    };
                    ui.painter().circle(rect.center(), 19.0, pal.bg, stroke);
                    let initial = if b.kind == 2 {
                        b.shown.rsplit(' ').next().unwrap_or("?").to_string()
                    } else {
                        b.shown.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default()
                    };
                    let ink = if b.kind == 0 { pal.text_faint } else { pal.text };
                    ui.painter().text(
                        rect.center(),
                        egui::Align2::CENTER_CENTER,
                        initial,
                        FontId::proportional(15.0),
                        ink,
                    );
                    let name: String = if b.shown.chars().count() > 10 {
                        format!("{}\u{2026}", b.shown.chars().take(9).collect::<String>())
                    } else {
                        b.shown.clone()
                    };
                    ui.label(RichText::new(name).size(11.5).color(ink));
                    if b.kind == 2 {
                        let r = resp
                            .on_hover_text(tr(lang, "voice_name_hint"))
                            .on_hover_cursor(egui::CursorIcon::PointingHand);
                        if r.clicked() {
                            editing = Some((b.key.clone(), String::new(), true));
                        }
                    }
                });
            });
        }
    });
    // naming a voice: type a name, or take one of the people expected that nobody has taken yet
    if let Some((key, buf, fresh)) = editing.as_mut() {
        let key = key.clone();
        let mut done: Option<String> = None;
        let mut cancel = false;
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(format!("{key} :")).size(12.0).color(pal.text_faint));
            let r = ui.add(
                egui::TextEdit::singleline(buf)
                    .hint_text(tr(lang, "voice_type_name"))
                    .desired_width(150.0)
                    .font(FontId::proportional(12.5)),
            );
            if std::mem::take(fresh) {
                r.request_focus();
            }
            if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) && !buf.trim().is_empty() {
                done = Some(buf.trim().to_string());
            }
            if ui.input(|i| i.key_pressed(Key::Escape)) {
                cancel = true;
            }
            for n in &v.free_names {
                if ui
                    .add(egui::Button::new(RichText::new(n).size(12.5).color(pal.accent)).stroke(Stroke::NONE))
                    .clicked()
                {
                    done = Some(n.clone());
                }
            }
        });
        if let Some(name) = done {
            *act = Some(crate::meeting::MeetingAction::NameVoice(bid, key, name));
            editing = None;
        } else if cancel {
            editing = None;
        }
    }
    // a voice that is speaking and has no name yet: ask who it is, with the people expected one click away
    if editing.is_none() {
        let asking =
            v.bubbles.iter().find(|b| b.kind == 2 && b.speaking && !v.guesses.iter().any(|(w, _)| *w == b.key));
        if let Some(b) = asking {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                ui.label(
                    RichText::new(tr(lang, "voice_who").replace("{n}", &b.shown)).size(12.0).color(pal.text_faint),
                );
                for n in v.free_names.iter().take(4) {
                    let chip = egui::Button::new(RichText::new(n).size(12.5).color(pal.accent)).stroke(Stroke::NONE);
                    if ui.add(chip).clicked() {
                        *act = Some(crate::meeting::MeetingAction::NameVoice(bid, b.key.clone(), n.clone()));
                    }
                }
                if crate::widgets::text_link(ui, pal, tr(lang, "voice_type_a_name")).clicked() {
                    editing = Some((b.key.clone(), String::new(), true));
                }
            });
        }
    }
    if editing.is_none() && !v.guesses.is_empty() {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            ui.label(RichText::new(tr(lang, "meeting_suggest")).size(12.0).color(pal.text_faint));
            for (who, name) in &v.guesses {
                let chip =
                    egui::Button::new(RichText::new(format!("{who} \u{2192} {name}")).size(12.5).color(pal.accent))
                        .stroke(Stroke::NONE);
                if ui.add(chip).on_hover_text(tr(lang, "meeting_suggest_hint")).clicked() {
                    *act = Some(crate::meeting::MeetingAction::NameVoice(bid, who.clone(), name.clone()));
                }
            }
        });
    }
    ui.ctx().data_mut(|d| match editing {
        Some(e) => {
            d.insert_temp(sid, e);
        }
        None => d.remove::<(String, String, bool)>(sid),
    });
}
