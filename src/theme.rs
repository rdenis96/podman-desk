//! The "Harbor" palette, in one place, and the egui style built from it.
use eframe::egui::{self, Color32, FontFamily, FontId, TextStyle};

#[derive(Clone, Copy)]
pub struct Palette {
    /// Central panel.
    pub bg: Color32,
    pub sidebar: Color32,
    /// Rows, settings panels, dialogs, toasts.
    pub surface: Color32,
    pub hover: Color32,
    /// Hairlines, meter tracks.
    pub border: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub accent: Color32,
    pub on_accent: Color32,
    /// Text on a button filled with `danger`.
    pub on_danger: Color32,
    /// Accent text on an accent tint (badges, chips, Soft buttons).
    pub accent_ink: Color32,
    pub running: Color32,
    pub danger: Color32,
    pub warn: Color32,
    /// Warning text on a tint of `warn`.
    pub warn_ink: Color32,
    pub idle: Color32,
    /// The memory chart's colour.
    pub mem: Color32,
    /// Behind the log text.
    pub code: Color32,
    /// Behind a segmented control.
    pub track: Color32,
}

const fn hex(v: u32) -> Color32 { Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8) }

const DARK: Palette = Palette {
    bg: hex(0x131B26), sidebar: hex(0x0F161F), surface: hex(0x1A2431), hover: hex(0x213042), border: hex(0x253447),
    text: hex(0xE7EEF6), muted: hex(0x8B9CB1), accent: hex(0x4FD1C5), on_accent: hex(0x062421), on_danger: hex(0x2A0808), accent_ink: hex(0x4FD1C5),
    running: hex(0x5AD68C), danger: hex(0xFF6E6E), warn: hex(0xF5B94A), warn_ink: hex(0xF5B94A), idle: hex(0x6E7F95),
    mem: hex(0x8B9CFF), code: hex(0x0B1118), track: hex(0x0D131B),
};

const LIGHT: Palette = Palette {
    bg: hex(0xF4F7FA), sidebar: hex(0xEAF0F5), surface: hex(0xFFFFFF), hover: hex(0xEEF3F8), border: hex(0xDCE4ED),
    text: hex(0x13202F), muted: hex(0x566579), accent: hex(0x0A746A), on_accent: hex(0xFFFFFF), on_danger: hex(0xFFFFFF), accent_ink: hex(0x07564F),
    running: hex(0x0F7A43), danger: hex(0xB82C2C), warn: hex(0xB7791F), warn_ink: hex(0x85520A), idle: hex(0x7D8A9B),
    mem: hex(0x5B6CF0), code: hex(0xF1F4F8), track: hex(0xE3EAF1),
};

pub fn pal(dark: bool) -> Palette { if dark { DARK } else { LIGHT } }

pub fn pal_of(ui: &egui::Ui) -> Palette { pal(ui.visuals().dark_mode) }

impl Palette {
    /// `c` at an opacity (0..1), for tints.
    pub fn tint(c: Color32, a: f32) -> Color32 { Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), (a * 255.0) as u8) }

    /// Green below 70 %, amber below 90 %, red above (and the accent for the plain case).
    pub fn load(&self, frac: f64) -> Color32 { if frac > 0.9 { self.danger } else if frac > 0.7 { self.warn } else { self.accent } }
}

/// Gives the title bar our theme while the window is still hidden. eframe creates the window in the OS theme and sends ours
/// just after showing it, too soon for Windows to repaint: a light bar stayed above a dark page until the focus changed.
#[cfg(windows)]
pub fn set_title_bar(window: &impl raw_window_handle::HasWindowHandle, pref: egui::ThemePreference) {
    #[link(name = "dwmapi")]
    unsafe extern "system" { fn DwmSetWindowAttribute(window: isize, attribute: u32, value: *const i32, size: u32) -> i32; }
    let dark = match pref { egui::ThemePreference::System => return, egui::ThemePreference::Dark => 1, egui::ThemePreference::Light => 0 };
    if let Ok(raw_window_handle::RawWindowHandle::Win32(w)) = window.window_handle().map(|h| h.as_raw()) {
        // DWMWA_USE_IMMERSIVE_DARK_MODE (20). Where Windows does not know it, the bar stays as it was.
        unsafe { DwmSetWindowAttribute(w.hwnd.get(), 20, &dark, 4) };
    }
}

/// System follows the OS and eframe keeps it current (winit's ThemeChanged event). Both the dark and the light
/// style get the custom look, so a switch at runtime needs nothing more.
pub fn apply_theme(ctx: &egui::Context, pref: egui::ThemePreference) {
    ctx.set_theme(pref);
    ctx.all_styles_mut(|st| {
        let p = pal(st.visuals.dark_mode);
        let dark = st.visuals.dark_mode;
        st.spacing.item_spacing = egui::vec2(8.0, 8.0);
        st.spacing.button_padding = egui::vec2(12.0, 5.0);
        st.animation_time = 0.12;
        // The bar runs in the margin beside the content: on its edge it would cover a panel's border.
        st.spacing.scroll.bar_outer_margin = -9.0;
        let prop = |s| FontId::new(s, FontFamily::Proportional);
        st.text_styles.insert(TextStyle::Small, prop(12.0));
        st.text_styles.insert(TextStyle::Body, prop(13.5));
        st.text_styles.insert(TextStyle::Button, prop(13.5));
        st.text_styles.insert(TextStyle::Heading, crate::fonts::strong(17.0));
        st.text_styles.insert(TextStyle::Monospace, FontId::new(12.5, FontFamily::Monospace));
        let v = &mut st.visuals;
        v.panel_fill = p.bg;
        v.window_fill = p.surface;
        v.extreme_bg_color = p.bg;
        v.faint_bg_color = p.hover;
        v.window_stroke = egui::Stroke::new(1.0, p.border);
        v.window_corner_radius = egui::CornerRadius::same(14);
        v.menu_corner_radius = egui::CornerRadius::same(10);
        v.window_shadow = egui::Shadow { offset: [0, 16], blur: 40, spread: 0, color: Color32::from_black_alpha(if dark { 140 } else { 45 }) };
        v.popup_shadow = egui::Shadow { offset: [0, 8], blur: 24, spread: 0, color: Color32::from_black_alpha(if dark { 120 } else { 40 }) };
        v.selection.bg_fill = Palette::tint(p.accent, 0.22);
        v.selection.stroke = egui::Stroke::new(1.5, p.accent);
        v.hyperlink_color = p.accent;
        let r = egui::CornerRadius::same(8);
        let w = &mut v.widgets;
        w.noninteractive.bg_stroke = egui::Stroke::new(1.0, p.border);
        w.noninteractive.fg_stroke = egui::Stroke::new(1.0, p.text);
        // Buttons are ghosts: no fill, no outline, a fill on hover.
        let press = if dark { hex(0x2A3B50) } else { hex(0xE0E8F0) };
        for (s, fill) in [(&mut w.inactive, Color32::TRANSPARENT), (&mut w.hovered, p.hover), (&mut w.active, press)] {
            s.weak_bg_fill = fill;
            s.bg_fill = fill;
            s.bg_stroke = egui::Stroke::NONE;
            s.fg_stroke = egui::Stroke::new(1.0, p.text);
            s.corner_radius = r;
            s.expansion = 0.0;
        }
        w.noninteractive.corner_radius = r;
        w.open.corner_radius = r;
        w.open.weak_bg_fill = p.hover;
        v.override_text_color = None;
    });
}
