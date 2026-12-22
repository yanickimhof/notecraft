//! The application icon the person picked in the settings. macOS shows it in the Dock and in Cmd+Tab while
//! the app runs; the Finder keeps the icon of the signed bundle, which the app never rewrites.

use eframe::egui;
use resvg::{tiny_skia, usvg};
use serde::{Deserialize, Serialize};

/// Apple's icon grid: the rounded square covers 824 of 1024 px (same value as in `build.rs`).
const MAC_BODY: f32 = 824.0 / 1024.0;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum IconStyle {
    #[default]
    Standard,
    Minimal,
    Nordic,
    Paper,
    Seasonal,
}

impl IconStyle {
    pub const ALL: [IconStyle; 5] =
        [IconStyle::Standard, IconStyle::Minimal, IconStyle::Nordic, IconStyle::Paper, IconStyle::Seasonal];

    /// Translation key of the name.
    pub fn key(self) -> &'static str {
        match self {
            IconStyle::Standard => "icon_standard",
            IconStyle::Minimal => "icon_minimal",
            IconStyle::Nordic => "icon_nordic",
            IconStyle::Paper => "icon_paper",
            IconStyle::Seasonal => "icon_seasonal",
        }
    }

    /// The drawing to use in a given month (1 to 12).
    pub fn svg(self, month: i8) -> &'static str {
        match self {
            IconStyle::Standard => include_str!("../../../assets/icon.svg"),
            IconStyle::Minimal => include_str!("../../../assets/icons/minimal.svg"),
            IconStyle::Nordic => include_str!("../../../assets/icons/nordic.svg"),
            IconStyle::Paper => include_str!("../../../assets/icons/paper.svg"),
            IconStyle::Seasonal => match month {
                3..=5 => include_str!("../../../assets/icons/spring.svg"),
                6..=8 => include_str!("../../../assets/icons/summer.svg"),
                9..=11 => include_str!("../../../assets/icons/autumn.svg"),
                _ => include_str!("../../../assets/icons/winter.svg"),
            },
        }
    }
}

pub fn current_month() -> i8 {
    jiff::Zoned::now().month()
}

/// The drawing on a transparent square of `size` px, covering the share `body` of it.
fn render(svg: &str, size: u32, body: f32) -> Option<tiny_skia::Pixmap> {
    let tree = usvg::Tree::from_data(svg.as_bytes(), &usvg::Options::default()).ok()?;
    let mut pixmap = tiny_skia::Pixmap::new(size, size)?;
    let s = body * size as f32 / tree.size().width();
    let margin = (1.0 - body) * size as f32 / 2.0;
    resvg::render(&tree, tiny_skia::Transform::from_row(s, 0.0, 0.0, s, margin, margin), &mut pixmap.as_mut());
    Some(pixmap)
}

/// A small preview for the settings row.
pub fn thumbnail(style: IconStyle, month: i8, px: u32) -> Option<egui::ColorImage> {
    let pixmap = render(style.svg(month), px, 1.0)?;
    Some(egui::ColorImage::from_rgba_premultiplied([px as usize, px as usize], pixmap.data()))
}

/// Shows the icon in the Dock and in Cmd+Tab. Must be called on the main thread.
#[cfg(target_os = "macos")]
pub fn apply(style: IconStyle, month: i8) {
    use objc2::{AnyThread as _, MainThreadMarker};
    use objc2_app_kit::{NSApplication, NSBitmapImageRep, NSDeviceRGBColorSpace, NSImage};
    use objc2_foundation_app::NSSize;

    const PX: u32 = 512;
    let Some(main_thread) = MainThreadMarker::new() else { return };
    // Standard is the icon of the bundle: handed back to macOS, it gets the same finish (tint, edge) as
    // the other icons, which an image set by the app does not
    if style == IconStyle::Standard {
        // SAFETY: a plain AppKit setter on the main thread; `None` restores the bundle icon.
        unsafe { NSApplication::sharedApplication(main_thread).setApplicationIconImage(None) };
        return;
    }
    let Some(pixmap) = render(style.svg(month), PX, MAC_BODY) else { return };
    let side = PX as isize;
    // SAFETY: AppKit allocates the pixel buffer (null planes): PX rows of PX premultiplied RGBA pixels,
    // which is exactly the length of the pixmap copied into it.
    unsafe {
        let Some(rep) = NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
            NSBitmapImageRep::alloc(),
            std::ptr::null_mut(),
            side,
            side,
            8,
            4,
            true,
            false,
            NSDeviceRGBColorSpace,
            side * 4,
            32,
        ) else {
            return;
        };
        let data = pixmap.data();
        std::ptr::copy_nonoverlapping(data.as_ptr(), rep.bitmapData(), data.len());
        let image = NSImage::initWithSize(NSImage::alloc(), NSSize::new(f64::from(PX), f64::from(PX)));
        image.addRepresentation(&rep);
        NSApplication::sharedApplication(main_thread).setApplicationIconImage(Some(&image));
    }
}

#[cfg(not(target_os = "macos"))]
pub fn apply(_style: IconStyle, _month: i8) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_renders_with_the_mac_margin() {
        for style in IconStyle::ALL {
            for month in 1..=12 {
                let p = render(style.svg(month), 128, MAC_BODY).expect("renders");
                let alpha = |x, y| p.pixel(x, y).expect("inside").alpha();
                assert_eq!(alpha(6, 64), 0, "{style:?}: the margin stays transparent");
                assert_eq!(alpha(16, 64), 255, "{style:?}: the body is opaque");
            }
        }
    }

    #[test]
    fn the_seasonal_icon_follows_the_month() {
        let svg = |m| IconStyle::Seasonal.svg(m);
        assert_eq!(svg(12), svg(2));
        assert_eq!(svg(3), svg(5));
        let seasons: std::collections::HashSet<_> = (1..=12).map(svg).collect();
        assert_eq!(seasons.len(), 4);
    }
}
