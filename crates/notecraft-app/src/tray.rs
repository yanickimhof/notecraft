//! The macOS menus: the icon at the right of the menu bar (open, new page, quick note, quick finder, quit)
//! and the application's own menus at the left. Both only ask; the app does the work.

/// What the person picked in the menu bar menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    Open,
    NewPage,
    QuickNote,
    Search,
    Settings,
    ImportFile,
    ImportFolder,
    ExportAll,
    Sidebar,
    Graph,
    Quit,
}

#[cfg(target_os = "macos")]
mod imp {
    use super::TrayAction;
    use crate::i18n::{Lang, tr};
    use std::sync::mpsc::{Receiver, channel};
    use tray_icon::menu::{Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem, Submenu};
    use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

    pub struct Tray {
        _icon: TrayIcon,
        _bar: Option<Menu>,
        rx: Receiver<TrayAction>,
    }

    /// A line segment (from, to, half thickness).
    type Stroke = ((f32, f32), (f32, f32), f32);

    /// A 36 px monochrome glyph: the app mark (an N in a rounded square, its diagonal rising to the right like the bar of the ø;
    /// the same as the app icon). macOS tints it to match the menu bar.
    fn glyph() -> Icon {
        const S: i32 = 36;
        let mut px = vec![0u8; (S * S * 4) as usize];
        // distance from a point to a segment
        fn dist(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
            let (vx, vy) = (b.0 - a.0, b.1 - a.1);
            let t = (((p.0 - a.0) * vx + (p.1 - a.1) * vy) / (vx * vx + vy * vy)).clamp(0.0, 1.0);
            ((p.0 - (a.0 + t * vx)).powi(2) + (p.1 - (a.1 + t * vy)).powi(2)).sqrt()
        }
        // outline of a rounded square centred at (18, 18): half size 14, corner radius 6, half thickness 1.5
        fn frame(p: (f32, f32)) -> f32 {
            let (half, r) = (14.0_f32, 6.0_f32);
            let q = ((p.0 - 18.0).abs() - (half - r), (p.1 - 18.0).abs() - (half - r));
            let outside = (q.0.max(0.0).powi(2) + q.1.max(0.0).powi(2)).sqrt();
            let d = outside + q.0.max(q.1).min(0.0) - r;
            d.abs() - 1.5
        }
        let strokes: [Stroke; 3] =
            [((12.0, 24.0), (12.0, 12.0), 1.8), ((12.0, 24.0), (24.0, 12.0), 1.8), ((24.0, 24.0), (24.0, 12.0), 1.8)];
        for y in 0..S {
            for x in 0..S {
                let p = (x as f32 + 0.5, y as f32 + 0.5);
                let d = strokes.iter().map(|(a, b, w)| dist(p, *a, *b) - w).fold(frame(p), f32::min);
                let alpha = (0.5 - d).clamp(0.0, 1.0);
                if alpha > 0.0 {
                    px[((y * S + x) * 4 + 3) as usize] = (alpha * 255.0) as u8;
                }
            }
        }
        Icon::from_rgba(px, S as u32, S as u32).expect("valid icon")
    }

    /// The menus at the left of the menu bar. There is no Edit menu: copy, paste and undo are
    /// handled by the window itself, and menu items would take their keys away from it.
    fn menu_bar(lang: Lang, ids: &mut Vec<(MenuId, TrayAction)>) -> Option<Menu> {
        let mut item = |key: &str, shortcut: Option<&str>, action: TrayAction| {
            let keys = shortcut.and_then(|s| s.parse().ok());
            let item = MenuItem::new(tr(lang, key), true, keys);
            ids.push((item.id().clone(), action));
            item
        };
        let line = PredefinedMenuItem::separator;

        let app = Submenu::new("NøteCraft", true);
        app.append_items(&[
            &PredefinedMenuItem::about(Some(tr(lang, "menu_about")), None),
            &line(),
            &item("menu_settings", Some("Cmd+,"), TrayAction::Settings),
            &line(),
            &PredefinedMenuItem::services(Some(tr(lang, "menu_services"))),
            &line(),
            &PredefinedMenuItem::hide(Some(tr(lang, "menu_hide"))),
            &PredefinedMenuItem::hide_others(Some(tr(lang, "menu_hide_others"))),
            &PredefinedMenuItem::show_all(Some(tr(lang, "menu_show_all"))),
            &line(),
            // not the system's own "quit": the app closes its window and saves on the way out
            &item("tray_quit", Some("Cmd+Q"), TrayAction::Quit),
        ])
        .ok()?;

        let file = Submenu::new(tr(lang, "menu_file"), true);
        file.append_items(&[
            &item("tray_new_page", Some("Cmd+N"), TrayAction::NewPage),
            &item("tray_quick_note", None, TrayAction::QuickNote),
            &item("tray_search", Some("Cmd+P"), TrayAction::Search),
            &line(),
            &item("menu_import_file", None, TrayAction::ImportFile),
            &item("menu_import_folder", None, TrayAction::ImportFolder),
            &item("menu_export_all", None, TrayAction::ExportAll),
        ])
        .ok()?;

        let view = Submenu::new(tr(lang, "menu_view"), true);
        view.append_items(&[
            &item("menu_sidebar", Some("Cmd+\\"), TrayAction::Sidebar),
            &item("menu_graph", None, TrayAction::Graph),
            &line(),
            &PredefinedMenuItem::fullscreen(Some(tr(lang, "menu_fullscreen"))),
        ])
        .ok()?;

        let window = Submenu::new(tr(lang, "menu_window"), true);
        window
            .append_items(&[
                &PredefinedMenuItem::minimize(Some(tr(lang, "menu_minimize"))),
                &PredefinedMenuItem::maximize(Some(tr(lang, "menu_zoom"))),
            ])
            .ok()?;

        let bar = Menu::new();
        bar.append_items(&[&app, &file, &view, &window]).ok()?;
        bar.init_for_nsapp();
        add_emoji_item();
        window.set_as_windows_menu_for_nsapp();
        Some(bar)
    }

    /// The keyboard's emoji key (Ctrl+Cmd+Space) only works when the menu bar holds the system's
    /// "Emoji & Symbols" item. It sits in a hidden menu, so that no editing shortcut changes.
    fn add_emoji_item() {
        use objc2::{MainThreadMarker, MainThreadOnly, sel};
        use objc2_app_kit::{NSApplication, NSEventModifierFlags, NSMenu, NSMenuItem};
        use objc2_foundation::ns_string;

        let Some(mtm) = MainThreadMarker::new() else { return };
        let Some(main) = NSApplication::sharedApplication(mtm).mainMenu() else { return };
        // SAFETY: the selector is a standard action of NSApplication, sent down the responder chain
        let item = unsafe {
            NSMenuItem::initWithTitle_action_keyEquivalent(
                NSMenuItem::alloc(mtm),
                ns_string!("Emoji & Symbols"),
                Some(sel!(orderFrontCharacterPalette:)),
                ns_string!(" "),
            )
        };
        item.setKeyEquivalentModifierMask(NSEventModifierFlags::Control | NSEventModifierFlags::Command);
        let menu = NSMenu::new(mtm);
        menu.setTitle(ns_string!("Edit"));
        menu.addItem(&item);
        let holder = NSMenuItem::new(mtm);
        holder.setSubmenu(Some(&menu));
        holder.setHidden(true);
        main.addItem(&holder);
    }

    impl Tray {
        /// Must be called on the main thread once the event loop runs (eframe's creation callback).
        pub fn new(ctx: &eframe::egui::Context, lang: Lang) -> Option<Tray> {
            let labels =
                ["tray_open", "tray_new_page", "tray_quick_note", "tray_search", "tray_quit"].map(|k| tr(lang, k));
            let menu = Menu::new();
            let open = MenuItem::new(labels[0], true, None);
            let new_page = MenuItem::new(labels[1], true, None);
            let quick_note = MenuItem::new(labels[2], true, None);
            let search = MenuItem::new(labels[3], true, None);
            let quit = MenuItem::new(labels[4], true, None);
            menu.append_items(&[&open, &new_page, &quick_note, &search, &PredefinedMenuItem::separator(), &quit])
                .ok()?;
            let mut ids = vec![
                (open.id().clone(), TrayAction::Open),
                (new_page.id().clone(), TrayAction::NewPage),
                (quick_note.id().clone(), TrayAction::QuickNote),
                (search.id().clone(), TrayAction::Search),
                (quit.id().clone(), TrayAction::Quit),
            ];
            let bar = menu_bar(lang, &mut ids);
            let (tx, rx) = channel();
            let ctx = ctx.clone();
            MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |e: MenuEvent| {
                if let Some((_, a)) = ids.iter().find(|(id, _)| *id == e.id) {
                    let _ = tx.send(*a);
                    ctx.request_repaint();
                }
            })));
            let icon = TrayIconBuilder::new()
                .with_menu(Box::new(menu))
                .with_icon_templated(glyph())
                .with_tooltip("NøteCraft")
                .build()
                .ok()?;
            Some(Tray { _icon: icon, _bar: bar, rx })
        }

        pub fn poll(&self) -> Option<TrayAction> {
            self.rx.try_recv().ok()
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod imp {
    use super::TrayAction;
    pub struct Tray;
    impl Tray {
        pub fn new(_ctx: &eframe::egui::Context, _lang: crate::i18n::Lang) -> Option<Tray> {
            None
        }
        pub fn poll(&self) -> Option<TrayAction> {
            None
        }
    }
}

pub use imp::Tray;
