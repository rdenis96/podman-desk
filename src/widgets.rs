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
    /// Filled red, for the button of a confirm dialog.
    DangerSolid,
    /// Accent tint, for the main action of a row (Start).
    Soft,
    /// Neutral tint, for the second action of a row (Stop).
    Tint,
}

fn button(ui: &mut egui::Ui, text: &str, tip: &str, tone: Tone, height: f32) -> bool {
    let p = pal_of(ui);
    // The text is part of the id: a press on Stop must not end on the Start that a refresh put in its place.
    ui.push_id(text, |ui| {
        let mix = |c: Color32, to: Color32, a: f32| c.lerp_to_gamma(to, a);
        // A filled button gets lighter under its dark text and darker under white text, so the text stays readable.
        let solid = |c: Color32| if ui.visuals().dark_mode { (mix(c, Color32::WHITE, 0.14), mix(c, Color32::BLACK, 0.14)) } else { (mix(c, Color32::BLACK, 0.12), mix(c, Color32::BLACK, 0.24)) };
        let tints = |c: Color32, a: [f32; 3]| (Palette::tint(c, a[0]), Palette::tint(c, a[1]), Palette::tint(c, a[2]));
        let ((fill, hover, press), fg) = match tone {
            Tone::Neutral => ((Color32::TRANSPARENT, p.hover, mix(p.hover, p.text, 0.12)), p.text),
            Tone::Primary => ((p.accent, solid(p.accent).0, solid(p.accent).1), p.on_accent),
            Tone::Danger => (tints(p.danger, [0.0, 0.08, 0.12]), p.danger),
            Tone::DangerSolid => ((p.danger, solid(p.danger).0, solid(p.danger).1), p.on_danger),
            Tone::Soft => (tints(p.accent, [0.14, 0.22, 0.30]), p.accent_ink),
            Tone::Tint => (tints(p.text, [0.08, 0.14, 0.20]), p.text),
        };
        let w = &mut ui.visuals_mut().widgets;
        for (s, f) in [(&mut w.inactive, fill), (&mut w.hovered, hover), (&mut w.active, press)] {
            s.weak_bg_fill = f;
            s.bg_fill = f;
            s.fg_stroke = Stroke::new(1.0, fg);
        }
        let r = ui.add(egui::Button::new(semi(text, 13.0)).min_size(vec2(0.0, height))).on_hover_cursor(CursorIcon::PointingHand);
        focus_ring(ui, &r, 8.0);
        (if tip.is_empty() { r } else { r.on_hover_text(tip) }).clicked()
    })
    .inner
}

/// A 30 px button.
pub fn action(ui: &mut egui::Ui, text: &str, tip: &str, tone: Tone) -> bool { button(ui, text, tip, tone, 30.0) }

/// The compact 26 px button of a list row.
pub fn action_s(ui: &mut egui::Ui, text: &str, tip: &str, tone: Tone) -> bool { button(ui, text, tip, tone, 26.0) }

/// A 30 x 30 ghost button with a painted glyph. `hot`: the row it sits in is hovered; otherwise it rests at a lower opacity.
pub fn icon_resp(ui: &mut egui::Ui, icon: Icon, hot: bool, danger: bool) -> egui::Response {
    let p = pal_of(ui);
    let (rect, r) = ui.allocate_exact_size(vec2(30.0, 30.0), Sense::click());
    let h = ui.ctx().animate_bool_with_time(r.id, r.hovered(), 0.12);
    ui.painter().rect_filled(rect, 8.0, Palette::tint(if danger { p.danger } else { p.hover }, if danger { 0.14 * h } else { h }));
    let base = if danger { p.danger } else { p.text };
    let col = if hot || r.hovered() || r.has_focus() { base } else { base.gamma_multiply(if danger { 0.75 } else { 0.55 }) };
    icons::paint(ui.painter(), icon, rect.center(), 16.0, col);
    focus_ring(ui, &r, 8.0);
    r.on_hover_cursor(CursorIcon::PointingHand)
}

pub fn icon_button(ui: &mut egui::Ui, icon: Icon, tip: &str, hot: bool) -> bool { icon_resp(ui, icon, hot, false).on_hover_text(tip).clicked() }

/// The ⋯ button and the menu it opens: the actions a row uses less often, or that destroy something. `key` names the row's
/// item, so an open menu stays with it when the rows change places.
pub fn more(ui: &mut egui::Ui, key: &str, hot: bool, items: impl FnOnce(&mut egui::Ui)) {
    let r = icon_resp(ui, Icon::More, hot, false).on_hover_text(t("More actions"));
    egui::Popup::menu(&r).id(egui::Id::unique(("menu", key))).show(|ui| { ui.set_min_width(150.0); items(ui) });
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
    // Relative to the track: only a change of segment moves the chip, not a control that moves with the window.
    let (ax, aw) = (rect.left() + ui.ctx().animate_value_with_time(id.with("x"), cx - rect.left(), 0.16), ui.ctx().animate_value_with_time(id.with("w"), cw, 0.16));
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
        focus_ring(ui, &r, 7.0);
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
    ui.painter().rect_filled(rect, 11.0, p.idle.lerp_to_gamma(p.accent, k));
    let cx = egui::lerp((rect.left() + 11.0)..=(rect.right() - 11.0), k);
    ui.painter().circle_filled(egui::pos2(cx, rect.center().y + 0.5), 8.5, Color32::from_black_alpha(40));
    ui.painter().circle_filled(egui::pos2(cx, rect.center().y), 8.0, if *on { Color32::WHITE } else { Color32::from_rgb(0xF4, 0xF7, 0xFA) });
    focus_ring(ui, &r, 11.0);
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
        ui.painter().rect_stroke(rect.shrink(0.75), 4.5, Stroke::new(1.5, if r.hovered() { p.accent } else { p.muted.gamma_multiply(0.85) }), egui::StrokeKind::Middle);
    }
    focus_ring(ui, &r, 4.5);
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

/// The look of a field: darker than the surface it sits on, with a hairline outline.
fn outlined<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let p = pal_of(ui);
    ui.scope(|ui| {
        let w = &mut ui.visuals_mut().widgets;
        for (s, line) in [(&mut w.inactive, p.border), (&mut w.hovered, p.muted), (&mut w.active, p.accent)] {
            s.weak_bg_fill = p.bg;
            s.bg_stroke = Stroke::new(1.0, line);
        }
        add(ui)
    })
    .inner
}

/// A text box that reads as a field.
pub fn input(ui: &mut egui::Ui, text: &mut String, hint: &str, width: f32) -> egui::Response {
    outlined(ui, |ui| ui.add(egui::TextEdit::singleline(text).hint_text(hint).desired_width(width).margin(egui::Margin::symmetric(10, 7))))
}

/// A dialog field: the label above, the box the full width.
pub fn field(ui: &mut egui::Ui, label: &str, text: &mut String, hint: &str) -> egui::Response {
    let p = pal_of(ui);
    ui.label(semi(label, 12.5).color(p.muted));
    let w = ui.available_width();
    input(ui, text, hint, w)
}

/// A dialog field for a list, one entry per line, `rows` lines tall. Tab goes to the next field.
pub fn field_lines(ui: &mut egui::Ui, label: &str, text: &mut String, hint: &str, rows: usize) -> egui::Response {
    let p = pal_of(ui);
    ui.label(semi(label, 12.5).color(p.muted));
    let w = ui.available_width();
    outlined(ui, |ui| ui.add(egui::TextEdit::multiline(text).hint_text(hint).desired_width(w).desired_rows(rows).margin(egui::Margin::symmetric(10, 7))))
}

/// A dialog field for a number: drag it or type. As wide as the room it is given, so several share a line through `ui.columns`.
pub fn num_field(ui: &mut egui::Ui, label: &str, n: &mut u32, range: std::ops::RangeInclusive<u32>, speed: f64) {
    let p = pal_of(ui);
    ui.vertical(|ui| {
        ui.label(semi(label, 12.5).color(p.muted));
        let size = vec2(ui.available_width(), 34.0);
        let r = outlined(ui, |ui| ui.add(egui::DragValue::new(n).range(range).speed(speed).min_size(size)));
        // Enter takes over the number and nothing more: it must not also press the main button of the dialog (see `modal`).
        if r.lost_focus() { ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter)); }
    });
}

/// The keyboard focus outline of a hand-painted control. Outside it with a gap, to show on a control filled with the accent too.
pub fn focus_ring(ui: &egui::Ui, r: &egui::Response, radius: f32) {
    if r.has_focus() { ui.painter().rect_stroke(r.rect.expand(1.0), radius + 1.0, Stroke::new(1.5, pal_of(ui).accent), egui::StrokeKind::Outside); }
}

/// A turning arc that fills `at`. egui's own spinner shrinks to a dot for part of its cycle, which at 16 px looks like dirt.
pub fn spinner(ui: &egui::Ui, at: Rect) {
    if !ui.is_rect_visible(at) { return; }
    let turn = ui.input(|i| i.time).fract() as f32 * std::f32::consts::TAU;
    let pts = (0..=20).map(|i| at.center() + egui::Vec2::angled(turn + i as f32 / 20.0 * 4.7) * (at.width() / 2.0 - 1.0)).collect();
    ui.painter().add(egui::Shape::line(pts, Stroke::new(2.0, pal_of(ui).accent)));
    // Not on every frame: that redraws the whole window at the screen's refresh rate for as long as a pull takes.
    ui.ctx().request_repaint_after(std::time::Duration::from_millis(33));
}

/// A spinner in the flow of a row.
pub fn spin(ui: &mut egui::Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
    spinner(ui, r);
}

/// A spinner and what is being waited for.
pub fn waiting(ui: &mut egui::Ui, text: &str) {
    spin(ui);
    ui.label(RichText::new(text).color(pal_of(ui).muted));
}

/// A list that has not arrived yet. A quick one shows nothing instead of a flash.
pub fn loading(ui: &mut egui::Ui) {
    let id = egui::Id::unique("loading");
    let (now, pass) = (ui.input(|i| i.time), ui.ctx().cumulative_pass_nr());
    // (last pass it was shown in, when it first was): a pass without it starts the wait over.
    let since = ui.data(|d| d.get_temp::<(u64, f64)>(id)).filter(|(last, _)| last + 1 >= pass).map_or(now, |x| x.1);
    ui.data_mut(|d| d.insert_temp(id, (pass, since)));
    let left = 0.15 - (now - since);
    if left > 0.0 { ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(left)); return; }
    ui.add_space(56.0);
    ui.vertical_centered(|ui| waiting(ui, t("Loading…")));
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
                // A lone label is lower than the control (30 at most) and would sit at its top.
                ui.set_min_height(30.0);
                if help.is_empty() { ui.add(egui::Label::new(semi(label, 13.5))); } else { text(ui, w - control_w - 24.0); }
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
                        ui.add(egui::Label::new(text.color(p.text)).wrap());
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
    // Never wider than its row: a long connection name would push the whole page off the window.
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), egui::FontId::proportional(13.0), Color32::PLACEHOLDER);
    job.wrap = egui::text::TextWrapping::truncate_at_width(ui.max_rect().width() - 22.0);
    let galley = ui.painter().layout_job(job);
    let (rect, r) = ui.allocate_exact_size(vec2(galley.size().x + 22.0, 28.0), Sense::click());
    let (fill, stroke, fg) = if on { (Palette::tint(p.accent, 0.16), Stroke::new(1.0, Palette::tint(p.accent, 0.6)), p.accent_ink) } else { (if r.hovered() { p.hover } else { Color32::TRANSPARENT }, Stroke::new(1.0, p.border), p.text) };
    ui.painter().rect(rect, 14.0, fill, stroke, egui::StrokeKind::Inside);
    let r = if galley.elided { r.on_hover_text(text) } else { r };
    ui.painter().galley(rect.center() - galley.size() * 0.5, galley, fg);
    focus_ring(ui, &r, 14.0);
    r.on_hover_cursor(CursorIcon::PointingHand).clicked()
}
