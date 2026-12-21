//! The notification-area (Windows) / menu-bar (macOS) icon. Its callbacks run on the event-loop thread, so they only
//! post a `Cmd` and wake the app with `request_repaint`; `App::logic` does the work, also while the window is hidden.
use crate::i18n::t;
use eframe::egui;
use std::sync::mpsc::Sender;

pub enum Cmd { Open, StopAll, Quit }

/// The sidebar logo as an `n` x `n` RGBA image: a sea-glass rounded square (lighter at the top) with the white boat of
/// `icons::Icon::Hull`, in the same units. Used for the tray, the window, and (via `write_app_icon`) icon.png / icon.ico.
pub fn icon_rgba(n: u32) -> Vec<u8> {
    let (top, bottom) = ([45.0f32, 212.0, 191.0], [14.0f32, 148.0, 136.0]);
    let half = n as f32 / 2.0;
    let m = n as f32 / 32.0; // margin, so the square does not touch the edge
    let r = (half - m) * 0.57; // corner radius: 8 of the sidebar logo's 28
    let k = (half - m) / 12.45; // pixels per icon unit: the hull is drawn 18 wide on the 28 square
    let inside = |x: f32, y: f32| -> (bool, bool) {
        let d = ((x - half).abs() - (half - m - r)).max(0.0).hypot(((y - half).abs() - (half - m - r)).max(0.0));
        let (u, v) = ((x - half) / k, (y - half) / k);
        // Hull: trapezoid; mast: 1.5 wide; sail: triangle right of the mast.
        let hull = (0.5..=4.5).contains(&v) && u.abs() <= 6.5 - 2.5 * (v - 0.5) / 4.0;
        let mast = u.abs() <= 0.75 && (-6.0..=0.5).contains(&v);
        let sail = u >= 0.8 && (-6.0..=-1.2).contains(&v) && u <= 0.8 + 4.0 * (v + 6.0) / 4.8;
        (d <= r, hull || mast || sail)
    };
    let mut px = Vec::with_capacity((n * n * 4) as usize);
    for y in 0..n {
        let t = y as f32 / n as f32;
        let bg: Vec<f32> = (0..3).map(|i| top[i] + (bottom[i] - top[i]) * t).collect();
        for x in 0..n {
            // 4 x 4 samples per pixel for smooth edges.
            let (mut cov, mut ink) = (0.0f32, 0.0f32);
            for sy in 0..4 {
                for sx in 0..4 {
                    let (sq, glyph) = inside(x as f32 + (sx as f32 + 0.5) / 4.0, y as f32 + (sy as f32 + 0.5) / 4.0);
                    if sq { cov += 1.0 / 16.0; if glyph { ink += 1.0 / 16.0; } }
                }
            }
            let w = if cov > 0.0 { ink / cov } else { 0.0 };
            let c = |i: usize| (bg[i] + (255.0 - bg[i]) * w).round() as u8;
            px.extend([c(0), c(1), c(2), (cov * 255.0).round() as u8]);
        }
    }
    px
}

#[cfg(any(windows, target_os = "macos"))]
pub struct Tray(tray_icon::TrayIcon);

#[cfg(not(any(windows, target_os = "macos")))]
pub struct Tray;

#[cfg(any(windows, target_os = "macos"))]
impl Tray {
    /// None when the platform has no tray (or refuses): the window's close button then quits, as before.
    /// Must run on the main thread once the event loop exists.
    pub fn new(ctx: &egui::Context, tx: Sender<Cmd>) -> Option<Self> {
        use tray_icon::{menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem}, Icon, MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
        let (open, stop, quit) = (MenuItem::new(t("Open Tender"), true, None), MenuItem::new(t("Stop all running"), true, None), MenuItem::new(t("Quit"), true, None));
        let menu = Menu::new();
        menu.append(&open).ok()?;
        menu.append(&stop).ok()?;
        menu.append(&PredefinedMenuItem::separator()).ok()?;
        menu.append(&quit).ok()?;
        let (open_id, stop_id, quit_id) = (open.id().clone(), stop.id().clone(), quit.id().clone());
        let icon = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .with_tooltip("Tender")
            .with_icon(Icon::from_rgba(icon_rgba(32), 32, 32).ok()?)
            .build().ok()?;
        let (tx2, ctx, ctx2) = (tx.clone(), ctx.clone(), ctx.clone());
        MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |e: MenuEvent| {
            let c = if e.id == open_id { Cmd::Open } else if e.id == stop_id { Cmd::StopAll } else if e.id == quit_id { Cmd::Quit } else { return };
            let _ = tx.send(c);
            ctx.request_repaint();
        })));
        TrayIconEvent::set_event_handler(Some(move |e: TrayIconEvent| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
                let _ = tx2.send(Cmd::Open);
                ctx2.request_repaint();
            }
        }));
        Some(Self(icon))
    }

    pub fn set_tooltip(&self, text: &str) { let _ = self.0.set_tooltip(Some(text)); }
}

#[cfg(not(any(windows, target_os = "macos")))]
impl Tray {
    pub fn new(_: &egui::Context, _: Sender<Cmd>) -> Option<Self> { None }
    pub fn set_tooltip(&self, _: &str) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_is_a_rounded_square_with_a_boat() {
        let px = icon_rgba(64);
        let at = |x: usize, y: usize| &px[(y * 64 + x) * 4..][..4];
        assert_eq!(px.len(), 64 * 64 * 4);
        assert_eq!(at(0, 0)[3], 0); // the corner is cut away
        let body = at(6, 32);
        assert!(body[3] == 255 && body[1] > 150 && body[0] < 60); // sea glass, opaque
        assert_eq!(at(32, 41), [255, 255, 255, 255]); // the hull
        assert_eq!(at(32, 26), [255, 255, 255, 255]); // the mast
        assert_eq!(at(36, 27), [255, 255, 255, 255]); // the sail
        assert_ne!(at(24, 24), [255, 255, 255, 255]); // left of the mast: no sail
    }

    /// Writes target/icon-<n>.rgba for the sizes of icon.ico; tools/make-icon.py turns them into icon.png and icon.ico.
    #[test]
    #[ignore]
    fn write_app_icon() {
        for n in [16, 24, 32, 48, 64, 128, 256] {
            std::fs::write(format!("{}/target/icon-{n}.rgba", env!("CARGO_MANIFEST_DIR")), icon_rgba(n)).unwrap();
        }
    }
}
