//! The notification-area (Windows) / menu-bar (macOS) icon. Its callbacks run on the event-loop thread, so they only
//! post a `Cmd` and wake the app with `request_repaint`; `App::logic` does the work, also while the window is hidden.
use crate::i18n::t;
use eframe::egui;
use std::sync::mpsc::Sender;

pub enum Cmd { Open, StopAll, Quit }

/// A rounded square in the accent colour with a white T, `n` x `n` pixels, RGBA.
pub fn icon_rgba(n: u32) -> Vec<u8> {
    let (acc, f) = ([79u8, 70, 229], n as f32 / 32.0);
    let (m, r) = (2.0 * f, 7.0 * f);
    let mut px = Vec::with_capacity((n * n * 4) as usize);
    for y in 0..n {
        for x in 0..n {
            let (cx, cy) = (x as f32 + 0.5, y as f32 + 0.5);
            // Distance from the square inset by the corner radius: inside the rounded shape when at most r.
            let d = ((cx - n as f32 / 2.0).abs() - (n as f32 / 2.0 - m - r)).max(0.0).hypot(((cy - n as f32 / 2.0).abs() - (n as f32 / 2.0 - m - r)).max(0.0));
            let tee = (cy > 8.0 * f && cy < 12.0 * f && cx > 8.0 * f && cx < 24.0 * f) || (cy >= 12.0 * f && cy < 25.0 * f && cx > 14.0 * f && cx < 18.0 * f);
            px.extend(if d > r { [0, 0, 0, 0] } else if tee { [255, 255, 255, 255] } else { [acc[0], acc[1], acc[2], 255] });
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
    fn icon_is_a_rounded_square_with_a_t() {
        let px = icon_rgba(32);
        let at = |x: usize, y: usize| &px[(y * 32 + x) * 4..][..4];
        assert_eq!(px.len(), 32 * 32 * 4);
        assert_eq!(at(0, 0)[3], 0); // the corner is cut away
        assert_eq!(at(4, 16), [79, 70, 229, 255]); // the body
        assert_eq!(at(16, 10), [255, 255, 255, 255]); // the bar of the T
        assert_eq!(at(16, 20), [255, 255, 255, 255]); // its stem
    }
}
