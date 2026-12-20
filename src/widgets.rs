//! The small components every page is built from: buttons, segmented control, toggle, checkbox, fields, panels, banners.
use crate::fonts::semi;
use crate::icons::{self, Icon};
use crate::i18n::t;
use crate::theme::{pal_of, Palette};
use eframe::egui::{self, vec2, Align, Color32, CursorIcon, Layout, Rect, RichText, Sense, Stroke};

#[derive(Clone, Copy, PartialEq)]
pub enum Tone {
    /// Ghost: no fill until hovered.
    Neutral,
    /// Filled accent.
    Primary,
    /// Ghost with red text.
    Danger,
    /// Filled red with white text, for the button of a confirm dialog.
    DangerSolid,
    /// Accent tint, for the main action of a row (Start).
    Soft,
    /// Neutral tint, for the second action of a row (Stop).
    Tint,
}

fn button(ui: &mut egui::Ui, text: &str, tip: &str, tone: Tone, height: f32) -> bool {
    let p = pal_of(ui);
    ui.scope(|ui| {
        let mix = |c: Color32, to: Color32, a: f32| c.lerp_to_gamma(to, a);
        let (fill, hover, press, fg) = match tone {
            Tone::Neutral => (Color32::TRANSPARENT, p.hover, mix(p.hover, p.text, 0.12), p.text),
            Tone::Primary => (p.accent, mix(p.accent, Color32::WHITE, 0.14), mix(p.accent, Color32::BLACK, 0.14), p.on_accent),
            Tone::Danger => (Color32::TRANSPARENT, Palette::tint(p.danger, 0.14), Palette::tint(p.danger, 0.24), p.danger),
            Tone::DangerSolid => (p.danger, mix(p.danger, Color32::WHITE, 0.14), mix(p.danger, Color32::BLACK, 0.14), Color32::WHITE),
            Tone::Soft => (Palette::tint(p.accent, 0.14), Palette::tint(p.accent, 0.24), Palette::tint(p.accent, 0.34), p.accent),
            Tone::Tint => (p.hover, mix(p.hover, p.text, 0.1), mix(p.hover, p.text, 0.2), p.text),
        };
        let w = &mut ui.visuals_mut().widgets;
        for (s, f) in [(&mut w.inactive, fill), (&mut w.hovered, hover), (&mut w.active, press)] {
            s.weak_bg_fill = f;
            s.bg_fill = f;
            s.fg_stroke = Stroke::new(1.0, fg);
        }
        let r = ui.add(egui::Button::new(semi(text, 13.0)).min_size(vec2(0.0, height))).on_hover_cursor(CursorIcon::PointingHand);
        (if tip.is_empty() { r } else { r.on_hover_text(tip) }).clicked()
    })
    .inner
}

/// A 30 px button.
pub fn action(ui: &mut egui::Ui, text: &str, tip: &str, tone: Tone) -> bool { button(ui, text, tip, tone, 30.0) }

/// The compact 26 px button of a list row.
pub fn action_s(ui: &mut egui::Ui, text: &str, tip: &str, tone: Tone) -> bool { button(ui, text, tip, tone, 26.0) }

/// A 30 x 30 ghost button with a painted glyph. `hot`: the row it sits in is hovered; otherwise it rests at 55 % opacity.
pub fn icon_resp(ui: &mut egui::Ui, icon: Icon, hot: bool, danger: bool) -> egui::Response {
    let p = pal_of(ui);
    let (rect, r) = ui.allocate_exact_size(vec2(30.0, 30.0), Sense::click());
    let h = ui.ctx().animate_bool_with_time(r.id, r.hovered(), 0.12);
    ui.painter().rect_filled(rect, 8.0, Palette::tint(if danger { p.danger } else { p.hover }, if danger { 0.14 * h } else { h }));
    let base = if danger { p.danger } else { p.text };
    let col = if hot || r.hovered() || r.has_focus() { base } else { base.gamma_multiply(0.55) };
    icons::paint(ui.painter(), icon, rect.center(), 16.0, col);
    r.on_hover_cursor(CursorIcon::PointingHand)
}

pub fn icon_button(ui: &mut egui::Ui, icon: Icon, tip: &str, hot: bool) -> bool { icon_resp(ui, icon, hot, false).on_hover_text(tip).clicked() }

/// The ⋯ button and the menu it opens: the actions a row uses less often, or that destroy something.
pub fn more(ui: &mut egui::Ui, hot: bool, items: impl FnOnce(&mut egui::Ui)) {
    let r = icon_resp(ui, Icon::More, hot, false).on_hover_text(t("More actions"));
    egui::Popup::menu(&r).show(|ui| { ui.set_min_width(150.0); items(ui) });
}

/// One entry of a ⋯ menu; closes the menu when picked. Danger entries are red.
pub fn item(ui: &mut egui::Ui, text: &str, danger: bool) -> bool {
    let p = pal_of(ui);
    let label = RichText::new(text);
    let picked = ui.button(if danger { label.color(p.danger) } else { label }).clicked();
    if picked { ui.close(); }
    picked
}

/// The sidebar's theme switch: a sun in dark mode, a crescent moon in light mode.
pub fn theme_button(ui: &mut egui::Ui, dark: bool, tip: &str) -> bool {
    icon_resp(ui, if dark { Icon::Sun } else { Icon::Moon }, true, false).on_hover_text(tip).clicked()
}

/// Width a segmented control needs.
pub fn seg_width(ui: &egui::Ui, items: &[(String, Option<usize>)], pad: f32) -> f32 {
    6.0 + items.iter().map(|(l, n)| seg_item_w(ui, l, *n, pad)).sum::<f32>()
}

fn text_w(ui: &egui::Ui, s: &str, font: egui::FontId) -> f32 { ui.painter().layout_no_wrap(s.to_string(), font, Color32::WHITE).size().x }

fn seg_item_w(ui: &egui::Ui, label: &str, count: Option<usize>, pad: f32) -> f32 {
    2.0 * pad + text_w(ui, label, crate::fonts::strong(13.0)) + count.map_or(0.0, |n| 6.0 + text_w(ui, &n.to_string(), egui::FontId::proportional(12.0)))
}

/// One rounded track, the chosen segment a raised chip that slides. Returns the segment clicked, if it is not the current one.
pub fn segmented(ui: &mut egui::Ui, id: impl std::hash::Hash + std::fmt::Debug, items: &[(String, Option<usize>)], cur: usize) -> Option<usize> {
    let p = pal_of(ui);
    let id = ui.make_persistent_id(id);
    // Tighter padding when the room is short.
    let pad = if seg_width(ui, items, 12.0) <= ui.available_width() { 12.0 } else { 7.0 };
    let widths: Vec<f32> = items.iter().map(|(l, n)| seg_item_w(ui, l, *n, pad)).collect();
    let (rect, _) = ui.allocate_exact_size(vec2(6.0 + widths.iter().sum::<f32>(), 30.0), Sense::hover());
    ui.painter().rect_filled(rect, 9.0, p.track);
    let mut x = rect.left() + 3.0;
    let mut spans = vec![];
    for w in &widths { spans.push((x, *w)); x += w; }
    let (cx, cw) = spans.get(cur).copied().unwrap_or((rect.left(), 0.0));
    let (ax, aw) = (ui.ctx().animate_value_with_time(id.with("x"), cx, 0.16), ui.ctx().animate_value_with_time(id.with("w"), cw, 0.16));
    let chip = Rect::from_min_size(egui::pos2(ax, rect.top() + 3.0), vec2(aw, 24.0));
    ui.painter().rect_filled(chip.translate(vec2(0.0, 1.0)), 7.0, Color32::from_black_alpha(if ui.visuals().dark_mode { 70 } else { 22 }));
    ui.painter().rect(chip, 7.0, p.surface, Stroke::new(1.0, Palette::tint(p.border, 0.7)), egui::StrokeKind::Inside);
    let mut clicked = None;
    for (i, ((label, count), (sx, sw))) in items.iter().zip(&spans).enumerate() {
        let seg = Rect::from_min_size(egui::pos2(*sx, rect.top() + 3.0), vec2(*sw, 24.0));
        let r = ui.interact(seg, id.with(i), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        if r.clicked() && i != cur { clicked = Some(i); }
        let col = if i == cur || r.hovered() { p.text } else { p.muted };
        let galley = ui.painter().layout_no_wrap(label.clone(), crate::fonts::strong(13.0), col);
        let cw = count.map_or(0.0, |n| 6.0 + text_w(ui, &n.to_string(), egui::FontId::proportional(12.0)));
        let x0 = seg.center().x - (galley.size().x + cw) / 2.0;
        ui.painter().galley(egui::pos2(x0, seg.center().y - galley.size().y / 2.0), galley.clone(), col);
        if let Some(n) = count {
            ui.painter().text(egui::pos2(x0 + galley.size().x + 6.0, seg.center().y), egui::Align2::LEFT_CENTER, n.to_string(), egui::FontId::proportional(12.0), p.muted);
        }
    }
    clicked
}

/// A switch with an animated knob.
pub fn toggle(ui: &mut egui::Ui, on: &mut bool) -> egui::Response {
    let p = pal_of(ui);
    let (rect, mut r) = ui.allocate_exact_size(vec2(38.0, 22.0), Sense::click());
    if r.clicked() { *on = !*on; r.mark_changed(); }
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, ui.is_enabled(), *on, ""));
    let k = ui.ctx().animate_bool_with_time(r.id, *on, 0.15);
    let off = if ui.visuals().dark_mode { Color32::from_rgb(0x34, 0x46, 0x5C) } else { Color32::from_rgb(0xC3, 0xCF, 0xDB) };
    ui.painter().rect_filled(rect, 11.0, off.lerp_to_gamma(p.accent, k));
    let cx = egui::lerp((rect.left() + 11.0)..=(rect.right() - 11.0), k);
    ui.painter().circle_filled(egui::pos2(cx, rect.center().y + 0.5), 8.5, Color32::from_black_alpha(40));
    ui.painter().circle_filled(egui::pos2(cx, rect.center().y), 8.0, if *on { Color32::WHITE } else { Color32::from_rgb(0xF4, 0xF7, 0xFA) });
    r.on_hover_cursor(CursorIcon::PointingHand)
}

/// A 16 px rounded checkbox.
pub fn check_box(ui: &mut egui::Ui, on: &mut bool) -> egui::Response {
    let p = pal_of(ui);
    let (rect, mut r) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::click());
    if r.clicked() { *on = !*on; r.mark_changed(); }
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, ui.is_enabled(), *on, ""));
    if *on {
        ui.painter().rect_filled(rect, 4.5, p.accent);
        icons::paint(ui.painter(), Icon::Check, rect.center(), 12.0, p.on_accent);
    } else {
        ui.painter().rect_stroke(rect.shrink(0.75), 4.5, Stroke::new(1.5, if r.hovered() { p.accent } else { p.muted.gamma_multiply(0.7) }), egui::StrokeKind::Middle);
    }
    r.on_hover_cursor(CursorIcon::PointingHand)
}

/// The filled search field of a page's top bar: magnifier inside, an accent ring only while it has focus.
pub fn search_box(ui: &mut egui::Ui, text: &mut String, id: egui::Id, hint: &str, width: f32, fill: Color32) -> egui::Response {
    let p = pal_of(ui);
    ui.scope(|ui| {
        ui.visuals_mut().extreme_bg_color = fill;
        let margin = egui::Margin { left: 30, right: 8, top: 6, bottom: 6 };
        let r = ui.add(egui::TextEdit::singleline(text).id(id).hint_text(hint).desired_width(width).margin(margin));
        icons::paint(ui.painter(), Icon::Search, egui::pos2(r.rect.left() + 15.0, r.rect.center().y), 14.0, p.muted);
        r
    })
    .inner
}

/// A text box with a hairline outline, darker than the surface it sits on so that it reads as a field.
pub fn input(ui: &mut egui::Ui, text: &mut String, hint: &str, width: f32) -> egui::Response {
    let p = pal_of(ui);
    ui.scope(|ui| {
        ui.visuals_mut().widgets.inactive.bg_stroke = Stroke::new(1.0, p.border);
        ui.visuals_mut().widgets.hovered.bg_stroke = Stroke::new(1.0, p.muted);
        ui.add(egui::TextEdit::singleline(text).hint_text(hint).desired_width(width).margin(egui::Margin::symmetric(10, 7)))
    })
    .inner
}

/// A dialog field: the label above, the box the full width.
pub fn field(ui: &mut egui::Ui, label: &str, text: &mut String, hint: &str) -> egui::Response {
    let p = pal_of(ui);
    ui.label(semi(label, 12.5).color(p.muted));
    let w = ui.available_width();
    input(ui, text, hint, w)
}

/// True while nothing has been added to `ui` yet: the first row of a panel draws no divider above itself.
pub fn is_first(ui: &egui::Ui) -> bool { ui.min_rect().height() < 0.5 }

/// A hairline across the panel, inset from its edges.
pub fn divider(ui: &mut egui::Ui, inset: f32) {
    let p = pal_of(ui);
    let r = ui.max_rect();
    let y = ui.cursor().top();
    ui.painter().hline((r.left() + inset)..=(r.right() - inset), y, Stroke::new(1.0, Palette::tint(p.border, 0.6)));
}

/// The rounded surface rows live in.
pub fn panel_frame(ui: &egui::Ui) -> egui::Frame {
    let p = pal_of(ui);
    egui::Frame::new().fill(p.surface).stroke(Stroke::new(1.0, p.border)).corner_radius(12).inner_margin(egui::Margin::same(1))
}

/// One panel for a whole list: rows inside, no gaps; they draw their own dividers.
pub fn list_panel(ui: &mut egui::Ui, body: impl FnOnce(&mut egui::Ui)) {
    panel_frame(ui).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 0.0;
        body(ui);
    });
    ui.add_space(12.0);
}

/// A titled panel of settings or facts.
pub fn section(ui: &mut egui::Ui, title: &str, body: impl FnOnce(&mut egui::Ui)) {
    let p = pal_of(ui);
    ui.label(semi(title, 13.0).color(p.text));
    panel_frame(ui).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 0.0;
        body(ui);
    });
    ui.add_space(14.0);
}

/// A row of a panel: label and muted help on the left, the control on the right. `control_w` is the width the control needs;
/// when it does not fit beside the label, it goes below it.
pub fn setting_row(ui: &mut egui::Ui, label: &str, help: &str, control_w: f32, control: impl FnOnce(&mut egui::Ui)) {
    let p = pal_of(ui);
    if !is_first(ui) { divider(ui, 16.0); }
    let w = ui.available_width() - 32.0;
    let side = control_w + 24.0 + 160.0 <= w;
    egui::Frame::new().inner_margin(egui::Margin::symmetric(16, 11)).show(ui, |ui| {
        ui.set_width(w);
        let text = |ui: &mut egui::Ui, max: f32| {
            ui.vertical(|ui| {
                ui.set_max_width(max);
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(semi(label, 13.5));
                if !help.is_empty() { ui.label(RichText::new(help).size(12.0).color(p.muted)); }
            });
        };
        if side {
            ui.horizontal(|ui| {
                text(ui, w - control_w - 24.0);
                ui.with_layout(Layout::right_to_left(Align::Center), control);
            });
        } else {
            text(ui, w);
            ui.add_space(8.0);
            ui.horizontal_wrapped(control);
        }
    });
}

/// A tinted notice: glyph, wrapped text, buttons on the right.
pub fn banner(ui: &mut egui::Ui, color: Color32, icon: Icon, text: RichText, buttons: impl FnOnce(&mut egui::Ui)) {
    let p = pal_of(ui);
    egui::Frame::new()
        .fill(Palette::tint(color, if ui.visuals().dark_mode { 0.12 } else { 0.10 }))
        .stroke(Stroke::new(1.0, Palette::tint(color, 0.28)))
        .corner_radius(10)
        .inner_margin(egui::Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    buttons(ui);
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        let (r, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
                        icons::paint(ui.painter(), icon, r.center(), 16.0, color);
                        ui.add(egui::Label::new(text.color(if ui.visuals().dark_mode { p.text } else { color })).wrap());
                    });
                });
            });
        });
    ui.add_space(8.0);
}

/// A large muted glyph, a sentence and, when the page can create things, its button.
pub fn empty_state(ui: &mut egui::Ui, icon: Icon, msg: &str) {
    let p = pal_of(ui);
    ui.add_space(56.0);
    ui.vertical_centered(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(44.0, 44.0), Sense::hover());
        icons::paint(ui.painter(), icon, r.center(), 40.0, p.muted.gamma_multiply(0.55));
        ui.add_space(6.0);
        ui.label(RichText::new(msg).size(14.5).color(p.muted));
    });
}

/// A setting whose control needs the full width: label and help above, the control below.
pub fn setting_block(ui: &mut egui::Ui, label: &str, help: &str, control: impl FnOnce(&mut egui::Ui)) {
    let p = pal_of(ui);
    if !is_first(ui) { divider(ui, 16.0); }
    egui::Frame::new().inner_margin(egui::Margin::symmetric(16, 11)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 2.0;
        if !label.is_empty() { ui.label(semi(label, 13.5)); }
        if !help.is_empty() { ui.label(RichText::new(help).size(12.0).color(p.muted)); }
        ui.add_space(8.0);
        control(ui);
    });
}

/// A pill-shaped choice, for lists that can be long (connections); returns true when it is clicked.
pub fn chip_button(ui: &mut egui::Ui, text: &str, on: bool) -> bool {
    let p = pal_of(ui);
    let w = ui.painter().layout_no_wrap(text.to_string(), egui::FontId::proportional(13.0), Color32::WHITE).size().x + 22.0;
    let (rect, r) = ui.allocate_exact_size(vec2(w, 28.0), Sense::click());
    let (fill, stroke, fg) = if on { (Palette::tint(p.accent, 0.16), Stroke::new(1.0, Palette::tint(p.accent, 0.6)), p.accent) } else { (if r.hovered() { p.hover } else { Color32::TRANSPARENT }, Stroke::new(1.0, p.border), p.text) };
    ui.painter().rect(rect, 14.0, fill, stroke, egui::StrokeKind::Inside);
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, text, egui::FontId::proportional(13.0), fg);
    r.on_hover_cursor(CursorIcon::PointingHand).clicked()
}
