//! The OS UI font (Segoe UI / SF) in front of egui's bundled fonts, which stay as the fallback for any glyph it lacks.
use eframe::egui::{self, FontData, FontDefinitions, FontFamily, FontId, RichText};
use std::sync::Arc;

/// The family of titles, row names, buttons. Always registered (see `install`), so it is safe to use anywhere.
pub fn semibold_family() -> FontFamily { FontFamily::Name("semibold".into()) }

pub fn strong(size: f32) -> FontId { FontId::new(size, semibold_family()) }

/// Semibold text of a given size.
pub fn semi(text: impl Into<String>, size: f32) -> RichText { RichText::new(text).font(strong(size)) }

fn load(path: &std::path::Path, index: u32) -> Option<FontData> {
    let mut data = FontData::from_owned(std::fs::read(path).ok()?);
    data.index = index;
    Some(data)
}

/// Font files to try, in order, with the face index inside each file.
type Files = Vec<(std::path::PathBuf, u32)>;

/// (regular, semibold) candidates of the platform.
fn candidates() -> (Files, Files) {
    if cfg!(windows) {
        let dir = std::path::PathBuf::from(std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into())).join("Fonts");
        (vec![(dir.join("segoeui.ttf"), 0)], vec![(dir.join("seguisb.ttf"), 0)])
    } else if cfg!(target_os = "macos") {
        (["/System/Library/Fonts/SFNS.ttf", "/System/Library/Fonts/Helvetica.ttc"].map(|p| (p.into(), 0)).to_vec(), vec![])
    } else {
        (vec![], vec![])
    }
}

/// Read failures are silent: egui's own fonts stay in use.
pub fn install(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let (regular, semibold) = candidates();
    let pick = |list: Files| list.into_iter().find_map(|(p, i)| load(&p, i));
    if let Some(d) = pick(regular) {
        fonts.font_data.insert("os-ui".into(), Arc::new(d));
        fonts.families.get_mut(&FontFamily::Proportional).unwrap().insert(0, "os-ui".into());
    }
    // The semibold family falls back to the regular stack, so it always exists.
    let mut stack = fonts.families[&FontFamily::Proportional].clone();
    if let Some(d) = pick(semibold) {
        fonts.font_data.insert("os-ui-semibold".into(), Arc::new(d));
        stack.insert(0, "os-ui-semibold".into());
    }
    fonts.families.insert(semibold_family(), stack);
    ctx.set_fonts(fonts);
}
