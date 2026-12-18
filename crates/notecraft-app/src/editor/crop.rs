//! Cropping a picture: drag over the part to keep, the original file stays and the block points to the cut one.

use super::*;
use std::path::{Path, PathBuf};

/// The picture being cropped, and the part chosen so far (0 to 1 of its width and height).
pub(super) struct Crop {
    pub(super) bid: u64,
    pub(super) path: String,
    start: Option<egui::Pos2>,
    sel: Option<Rect>,
}

impl Crop {
    pub(super) fn new(bid: u64, path: &str) -> Self {
        Crop { bid, path: path.to_string(), start: None, sel: None }
    }
}

/// Cuts `part` (fractions of the picture) out of `file` into a new PNG next to it, which is returned.
pub(super) fn crop_file(file: &Path, part: Rect) -> Result<PathBuf, String> {
    let img = image::open(file).map_err(|e| e.to_string())?;
    let (w, h) = (img.width() as f32, img.height() as f32);
    let x = (part.min.x.clamp(0.0, 1.0) * w).round() as u32;
    let y = (part.min.y.clamp(0.0, 1.0) * h).round() as u32;
    let cw = ((part.width() * w).round() as u32).clamp(1, img.width() - x.min(img.width() - 1));
    let ch = ((part.height() * h).round() as u32).clamp(1, img.height() - y.min(img.height() - 1));
    let cut = img.crop_imm(x.min(img.width() - 1), y.min(img.height() - 1), cw, ch);
    let stem = file.file_stem().and_then(|s| s.to_str()).unwrap_or("picture");
    let mut out = file.with_file_name(format!("{stem}-crop.png"));
    let mut n = 2;
    while out.exists() {
        out = file.with_file_name(format!("{stem}-crop-{n}.png"));
        n += 1;
    }
    cut.save_with_format(&out, image::ImageFormat::Png).map_err(|e| e.to_string())?;
    Ok(out)
}

impl EditorState {
    /// The crop window, when a picture is being cropped. Returns whether a block changed.
    pub(super) fn crop_window(&mut self, ctx: &egui::Context, blocks: &mut [Block], env: &Env) -> bool {
        let Some(mut crop) = self.crop.take() else { return false };
        let mut keep_open = true;
        let mut apply = false;
        egui::Window::new(tr(env.lang, "crop_title"))
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                ui.label(RichText::new(tr(env.lang, "crop_hint")).size(12.0).color(env.pal.text_faint));
                let dims = crate::editor::image_dims(&env.root.join(&crop.path));
                if let (Some((pic, _)), Some((iw, ih))) = (crate::sealed::picture(env.root, &crop.path), dims) {
                    let k = (640.0 / iw as f32).min(420.0 / ih as f32).min(1.0);
                    let size = Vec2::new(iw as f32 * k, ih as f32 * k);
                    let resp = ui.add(pic.fit_to_exact_size(size).sense(Sense::drag()));
                    let norm = |p: egui::Pos2| {
                        egui::pos2(
                            ((p.x - resp.rect.min.x) / resp.rect.width()).clamp(0.0, 1.0),
                            ((p.y - resp.rect.min.y) / resp.rect.height()).clamp(0.0, 1.0),
                        )
                    };
                    if let Some(p) = resp.interact_pointer_pos() {
                        if resp.drag_started() {
                            crop.start = Some(norm(p));
                        }
                        if let (true, Some(s)) = (resp.dragged(), crop.start) {
                            crop.sel = Some(Rect::from_two_pos(s, norm(p)));
                        }
                    }
                    if let Some(sel) = crop.sel {
                        let abs = Rect::from_min_max(
                            resp.rect.min + sel.min.to_vec2() * resp.rect.size(),
                            resp.rect.min + sel.max.to_vec2() * resp.rect.size(),
                        );
                        let dim = Color32::from_black_alpha(130);
                        let p = ui.painter();
                        p.rect_filled(
                            Rect::from_min_max(resp.rect.min, egui::pos2(resp.rect.max.x, abs.min.y)),
                            0.0,
                            dim,
                        );
                        p.rect_filled(
                            Rect::from_min_max(egui::pos2(resp.rect.min.x, abs.max.y), resp.rect.max),
                            0.0,
                            dim,
                        );
                        p.rect_filled(
                            Rect::from_min_max(
                                egui::pos2(resp.rect.min.x, abs.min.y),
                                egui::pos2(abs.min.x, abs.max.y),
                            ),
                            0.0,
                            dim,
                        );
                        p.rect_filled(
                            Rect::from_min_max(
                                egui::pos2(abs.max.x, abs.min.y),
                                egui::pos2(resp.rect.max.x, abs.max.y),
                            ),
                            0.0,
                            dim,
                        );
                        p.rect_stroke(abs, 0.0, Stroke::new(2.0, env.pal.accent), egui::StrokeKind::Outside);
                    }
                } else {
                    ui.label("…");
                }
                ui.horizontal(|ui| {
                    let ready = crop.sel.is_some_and(|s| s.width() > 0.02 && s.height() > 0.02);
                    if ui.add_enabled(ready, egui::Button::new(tr(env.lang, "crop_apply"))).clicked() {
                        apply = true;
                    }
                    if ui.add_enabled(crop.sel.is_some(), egui::Button::new(tr(env.lang, "crop_reset"))).clicked() {
                        crop.sel = None;
                        crop.start = None;
                    }
                    if ui.button(tr(env.lang, "cancel")).clicked() {
                        keep_open = false;
                    }
                });
            });
        let mut changed = false;
        if apply {
            keep_open = false;
            if let (Some(sel), Some(at)) = (crop.sel, blocks.iter().position(|b| b.id == crop.bid)) {
                match crop_file(&env.root.join(&crop.path), sel) {
                    Ok(new) => {
                        let rel = Path::new(&crop.path).with_file_name(new.file_name().unwrap_or_default());
                        let before = blocks.to_vec();
                        blocks[at].kind = BlockKind::Image { path: rel.to_string_lossy().into_owned() };
                        blocks[at].width = 0;
                        self.record(env.key, &before, None);
                        changed = true;
                    }
                    Err(e) => eprintln!("crop error: {e}"),
                }
            }
        }
        if keep_open {
            self.crop = Some(crop);
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_crop_cuts_the_chosen_part_into_a_new_file_and_keeps_the_original() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("pic.png");
        let mut img = image::RgbaImage::from_pixel(100, 50, image::Rgba([255, 0, 0, 255]));
        for y in 0..50 {
            for x in 50..100 {
                img.put_pixel(x, y, image::Rgba([0, 0, 255, 255]));
            }
        }
        img.save(&file).unwrap();
        // the right half, the blue one
        let out = crop_file(&file, Rect::from_min_max(egui::pos2(0.5, 0.0), egui::pos2(1.0, 1.0))).unwrap();
        let cut = image::open(&out).unwrap().to_rgba8();
        assert_eq!(cut.dimensions(), (50, 50));
        assert_eq!(cut.get_pixel(0, 0).0, [0, 0, 255, 255]);
        assert_eq!(image::open(&file).unwrap().width(), 100, "the original is kept");
        // a second crop does not overwrite the first
        let second = crop_file(&file, Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(0.5, 1.0))).unwrap();
        assert_ne!(out, second);
        assert_eq!(image::open(&second).unwrap().to_rgba8().get_pixel(0, 0).0, [255, 0, 0, 255]);
    }
}
