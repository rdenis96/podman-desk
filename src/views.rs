//! One list view per tab. A list is one rounded panel; every row in it is a strip: status dot, title + subtitle,
//! port chips, inline meters, actions. Rows are laid out by hand (fixed height) so that titles truncate and nothing overlaps.
use crate::fonts::{semi, strong};
use crate::icons::{self, Icon};
use crate::podman::{ago, can_resume, can_start, can_stop, engine, first_name, health, human_size, open_url, port_items, ports, s, since, Engine, Stat};
use crate::i18n::{t, tf};
use crate::theme::{pal_of, Palette};
use crate::widgets::*;
use crate::{Act, Ask};
use eframe::egui::{self, pos2, text::{LayoutJob, TextFormat, TextWrapping}, vec2, Align, Color32, FontId, Layout, Rect, RichText, Sense, Stroke};
use serde_json::Value;
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;

pub type Stats = HashMap<String, Stat>;

fn stat_of<'a>(stats: &'a Stats, id: &str) -> Option<&'a Stat> { stats.get(short(id)) }

/// One inline meter of a row: a caption, a value and a thin bar. `load`: a high value is trouble, and colours the bar.
struct Meter { label: &'static str, text: String, frac: f64, load: bool }

/// What a list row shows. Everything but `key`, `title` and `sub` is optional.
struct Row<'a> {
    /// Names the item (a container id, not a place in the list): the ids of the row's widgets are made from it.
    key: &'a str,
    title: &'a str,
    sub: &'a str,
    dot: Option<Color32>,
    /// A soft ring round the dot (running containers).
    glow: bool,
    check: Option<&'a mut bool>,
    /// A small tinted label after the title (see `trouble`).
    chip: Option<(String, Color32)>,
    ports: &'a [(String, Option<String>)],
    meters: Option<[Meter; 2]>,
    /// Hover text of the row left of its actions; when none is given and the title is cut short, the full title and subtitle.
    tip: Option<String>,
    /// Members of a group are shifted right and get a guide line.
    indent: f32,
    height: f32,
    /// The group header: a chevron (its openness 0..1) and a click that is returned.
    chevron: Option<f32>,
}

impl<'a> Row<'a> {
    fn new(key: &'a str, title: &'a str, sub: &'a str) -> Self {
        Self { key, title, sub, dot: None, glow: false, check: None, chip: None, ports: &[], meters: None, tip: None, indent: 0.0, height: 54.0, chevron: None }
    }
}

/// Text cut with an ellipsis at `width`.
fn trunc(ui: &egui::Ui, text: &str, font: FontId, color: Color32, width: f32) -> Arc<egui::Galley> {
    let mut job = LayoutJob::single_section(text.to_string(), TextFormat::simple(font, color));
    job.wrap = TextWrapping::truncate_at_width(width.max(1.0));
    ui.painter().layout_job(job)
}

fn text_w(ui: &egui::Ui, text: &str, font: FontId) -> f32 { ui.painter().layout_no_wrap(text.to_string(), font, Color32::WHITE).size().x }

/// A tinted rounded label whose left edge is `at` and whose vertical centre is `cy`.
fn chip(ui: &egui::Ui, at: f32, cy: f32, text: &str, fg: Color32, bg: Color32) -> Rect {
    let font = FontId::proportional(11.5);
    let w = text_w(ui, text, font.clone()) + 14.0;
    let r = Rect::from_min_size(pos2(at, cy - 10.0), vec2(w, 20.0));
    ui.painter().rect_filled(r, 10.0, bg);
    ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, text, font, fg);
    r
}

const METER_W: f32 = 84.0;

/// `id` belongs to the row's item: the bar eases to a new value, the digits change at once.
fn meter(ui: &egui::Ui, at: Rect, id: egui::Id, m: &Meter) {
    let p = pal_of(ui);
    ui.painter().text(pos2(at.left(), at.top() + 7.0), egui::Align2::LEFT_CENTER, m.label, FontId::proportional(11.0), p.muted);
    ui.painter().text(pos2(at.right(), at.top() + 7.0), egui::Align2::RIGHT_CENTER, &m.text, FontId::proportional(12.0), p.text);
    let bar = Rect::from_min_size(pos2(at.left(), at.top() + 17.0), vec2(at.width(), 4.0));
    ui.painter().rect_filled(bar, 2.0, p.border);
    let f = ui.ctx().animate_value_with_time(id, m.frac.clamp(0.0, 1.0) as f32, 0.3);
    if f > 0.0 { ui.painter().rect_filled(Rect::from_min_size(bar.min, vec2((bar.width() * f).max(4.0), 4.0)), 2.0, if m.load { p.load(m.frac) } else { p.accent }); }
}

const CHIP_GAP: f32 = 6.0;

/// How many port chips fit in `room` (up to three, a "+N" chip stands for the rest; None: not even that one) and whether the
/// meters do. Meters matter more, so they go last. `ws` are the widths of all chips, `more` that of "+N", `meters` 0 without any.
fn fit(ws: &[f32], more: impl Fn(usize) -> f32, meters: f32, room: f32) -> (Option<usize>, bool) {
    let n = ws.len();
    let chips = |k: usize| ws[..k].iter().map(|w| w + CHIP_GAP).sum::<f32>() + if k < n { more(n - k) + CHIP_GAP } else { 0.0 };
    for m in [meters, 0.0] {
        for k in (0..=n.min(3)).rev().map(Some).chain([None]) {
            if k.map_or(0.0, chips) + m <= room { return (k, m > 0.0); }
        }
    }
    (None, false)
}

/// Draws one row of a list panel. `actions` go left to right and end at the row's right edge; their flag says whether the row
/// is hovered, for the resting opacity of icon buttons.
fn paint_row(ui: &mut egui::Ui, mut r: Row, actions: impl FnOnce(&mut egui::Ui, bool)) -> egui::Response {
    let p = pal_of(ui);
    if !is_first(ui) { divider(ui, 14.0); }
    // Ids follow the item, not its place: after a refresh that moves the rows, a press cannot end on another item.
    let id = egui::Id::unique(("row", r.key));
    let (_, rect) = ui.allocate_space(vec2(ui.available_width(), r.height));
    let resp = ui.interact(rect.shrink2(vec2(4.0, 2.0)), id, if r.chevron.is_some() { Sense::click() } else { Sense::hover() });
    let hot = ui.rect_contains_pointer(rect);
    let hv = ui.ctx().animate_bool_with_time(id, hot, 0.1);
    if hv > 0.0 { ui.painter().rect_filled(resp.rect, 8.0, p.hover.gamma_multiply(hv)); }
    if r.chevron.is_some() { focus_ring(ui, &resp, 8.0); }
    let inner = Rect::from_min_max(pos2(rect.left() + 14.0, rect.top()), pos2(rect.right() - 14.0, rect.bottom()));
    let cy = rect.center().y;
    let mut x = inner.left() + r.indent;
    if r.indent > 0.0 {
        ui.painter().line_segment([pos2(inner.left() + 8.0, rect.top()), pos2(inner.left() + 8.0, rect.bottom())], Stroke::new(2.0, Palette::tint(p.accent, 0.3)));
    }
    if let Some(open) = r.chevron {
        icons::chevron(ui.painter(), pos2(x + 7.0, cy), 14.0, open, p.muted);
        x += 22.0;
    }
    if let Some(on) = r.check.take() {
        let at = Rect::from_center_size(pos2(x + 8.0, cy), vec2(16.0, 16.0));
        // A child, not scope_builder: scope_builder would move this ui's cursor back up to the box's bottom.
        check_box(&mut ui.new_child(egui::UiBuilder::new().scope_id(id.with("check")).max_rect(at)), on);
        x += 26.0;
    }
    if let Some(c) = r.dot {
        if r.glow { ui.painter().circle_filled(pos2(x + 5.0, cy), 7.5, Palette::tint(c, 0.22)); }
        ui.painter().circle_filled(pos2(x + 5.0, cy), 4.0, c);
        x += 20.0;
    }
    // The actions' width is remembered from the pass before: so everything can be laid out in reading order, which Tab follows.
    let actions_w = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(0.0);
    let right = if actions_w > 1.0 { inner.right() - actions_w - 12.0 } else { inner.right() };

    // Port chips and meters, only as far as there is room: the title keeps at least 150 pt.
    let chip_font = FontId::proportional(12.0);
    let port_w = |s: &str| text_w(ui, s, chip_font.clone()) + 16.0;
    let port_ws: Vec<f32> = r.ports.iter().map(|(s, _)| port_w(s)).collect();
    let meters_w = if r.meters.is_some() { 2.0 * METER_W + 14.0 + 16.0 } else { 0.0 };
    let (chips, show_m) = fit(&port_ws, |n| port_w(&format!("+{n}")), meters_w, right - x - 150.0 - 10.0);
    let mut edge = right;
    if let (true, Some(ms)) = (show_m, &r.meters) {
        for (i, m) in ms.iter().enumerate() {
            meter(ui, Rect::from_min_size(pos2(right - (2 - i) as f32 * METER_W - (1 - i) as f32 * 14.0, cy - 11.0), vec2(METER_W, 22.0)), id.with(("meter", i)), m);
        }
        edge -= meters_w;
    }
    let mut on_port = false;
    if let Some(k) = chips.filter(|_| !r.ports.is_empty()) {
        let mut shown_ports = r.ports[..k].to_vec();
        if k < r.ports.len() { shown_ports.push((format!("+{}", r.ports.len() - k), None)); }
        let ws: Vec<f32> = shown_ports.iter().map(|(s, _)| port_w(s)).collect();
        edge -= ws.iter().map(|w| w + CHIP_GAP).sum::<f32>() - CHIP_GAP;
        let mut px = edge;
        for (i, ((label, open), w)) in shown_ports.iter().zip(&ws).enumerate() {
            let cr = Rect::from_min_size(pos2(px, cy - 11.0), vec2(*w, 22.0));
            let port = open.as_ref().map(|url| (url, ui.interact(cr, id.with(("port", i)), Sense::click())));
            let hovered = port.as_ref().is_some_and(|x| x.1.hovered());
            let (fg, bg) = if open.is_some() { (p.accent_ink, Palette::tint(p.accent, if hovered { 0.22 } else { 0.14 })) } else { (p.muted, Palette::tint(p.muted, 0.10)) };
            ui.painter().rect_filled(cr, 6.0, bg);
            ui.painter().text(cr.center(), egui::Align2::CENTER_CENTER, label, chip_font.clone(), fg);
            if let Some((url, pr)) = port {
                focus_ring(ui, &pr, 6.0);
                if pr.clicked() { open_url(url); }
                pr.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tf!("Open {url}", url = url));
            }
            on_port |= hovered;
            px += w + CHIP_GAP;
        }
        edge -= 16.0;
    }

    // Title and subtitle.
    let avail = (edge - x).max(40.0);
    let chip_w = r.chip.as_ref().map_or(0.0, |(c, _)| text_w(ui, c, FontId::proportional(11.5)) + 14.0 + 8.0);
    let title = trunc(ui, r.title, strong(14.0), p.text, avail - chip_w);
    let sub = (!r.sub.is_empty()).then(|| trunc(ui, r.sub, FontId::proportional(12.0), p.muted, avail));
    let cut = text_w(ui, r.title, strong(14.0)) > avail - chip_w + 0.5 || (!r.sub.is_empty() && text_w(ui, r.sub, FontId::proportional(12.0)) > avail + 0.5);
    let block = title.size().y + sub.as_ref().map_or(0.0, |g| 2.0 + g.size().y);
    let top = cy - block / 2.0;
    let (tw, th) = (title.size().x, title.size().y);
    ui.painter().galley(pos2(x, top), title, p.text);
    if let Some((c, col)) = &r.chip { chip(ui, x + tw + 8.0, top + th / 2.0, c, if *col == p.warn { p.warn_ink } else { *col }, Palette::tint(*col, 0.12)); }
    if let Some(g) = sub { ui.painter().galley(pos2(x, top + th + 2.0), g, p.muted); }

    let area = Rect::from_min_max(pos2(inner.right() - actions_w, rect.top()), inner.max);
    let mut aui = ui.new_child(egui::UiBuilder::new().scope_id(id.with("actions")).max_rect(area).layout(Layout::left_to_right(Align::Center)));
    aui.spacing_mut().item_spacing.x = 2.0;
    actions(&mut aui, hot);
    let used = aui.min_rect().width();
    if (used - actions_w).abs() > 0.5 {
        ui.data_mut(|d| d.insert_temp(id, used));
        ui.ctx().request_discard("row actions changed width");
    }
    // Over the actions the row's hover text would cover the buttons.
    if on_port || ui.input(|i| i.pointer.latest_pos()).is_some_and(|m| m.x > right) { return resp; }
    let tip = r.tip.take().or_else(|| cut.then(|| if r.sub.is_empty() { r.title.to_string() } else { format!("{}\n{}", r.title, r.sub) }));
    match tip { Some(tip) => resp.on_hover_text(tip), None => resp }
}

/// A plain row: title, subtitle, actions.
fn row(ui: &mut egui::Ui, key: &str, title: &str, sub: &str, actions: impl FnOnce(&mut egui::Ui, bool)) {
    paint_row(ui, Row::new(key, title, sub), actions);
}

/// The buttons that start and stop a row's item. While a command runs on it, a spinner in their place, as wide as they are.
/// The keyboard's place stays on the spinner and then goes to the button that takes over, instead of back to the start of the window.
fn run_buttons(ui: &mut egui::Ui, busy: bool, buttons: impl FnOnce(&mut egui::Ui)) {
    let spin = ui.scope_id().with("spinner");
    let focused = ui.memory(|m| m.focused());
    if !busy && focused == Some(spin) { ui.memory_mut(|m| { m.surrender_focus(spin); m.move_focus(egui::FocusDirection::Next); }); }
    let r = ui.scope(|ui| {
        if busy { ui.set_invisible(); ui.set_min_width(16.0); }
        buttons(ui);
    }).response.rect;
    if !busy { return; }
    let at = Rect::from_center_size(r.center(), vec2(16.0, 16.0));
    let resp = ui.interact(at, spin, Sense::focusable_noninteractive());
    if focused.and_then(|id| ui.ctx().read_response(id)).is_some_and(|f| r.contains_rect(f.rect)) { resp.request_focus(); }
    focus_ring(ui, &resp, 8.0);
    spinner(ui, at);
}

/// The parts of a subtitle that are there, separated by dots.
fn dots(parts: &[&str]) -> String { parts.iter().filter(|x| !x.is_empty()).copied().collect::<Vec<_>>().join("  ·  ") }

/// "1 container" / "4 containers".
fn n_containers(n: usize) -> String { if n == 1 { t("1 container").into() } else { tf!("{n} containers", n = n) } }

/// `verb` and what it acts on, as `Act::Exec` takes them.
fn cmd(verb: &str, ids: &[String]) -> Vec<String> { [verb.to_string()].into_iter().chain(strings(ids)).collect() }

fn cpu_text(c: f64) -> String { format!("{c:.1}%") }

/// "112.5% (1.1 of 24 cores)": the engines count one busy core as 100%, which the number alone does not tell.
fn cpu_long(c: f64, cores: u64) -> String {
    if cores == 0 { return cpu_text(c); }
    let used = c / 100.0;
    tf!("{pct} ({used} of {cores} cores)", pct = cpu_text(c), used = if used < 0.1 { format!("{used:.2}") } else { format!("{used:.1}") }, cores = cores)
}

/// The CPU bar is full when all cores are busy (one, while their number is not known). It keeps its colour: a busy CPU is
/// normal, memory near its limit is not.
fn meters_of(cpu: f64, cores: u64, mem: u64, mem_frac: f64) -> [Meter; 2] {
    [Meter { label: t("CPU"), text: cpu_text(cpu), frac: cpu / 100.0 / cores.max(1) as f64, load: false }, Meter { label: t("Mem"), text: human_size(mem), frac: mem_frac, load: true }]
}

/// The row's hover text: what the inline meters leave out.
fn container_tip(name: &str, sub: &str, links: &[(String, Option<String>)], health: Option<&str>, st: Option<&Stat>) -> String {
    let mut lines = vec![name.to_string(), sub.to_string()];
    if let Some(h) = health { lines.push(format!("{}: {h}", t("Health"))); }
    if !links.is_empty() { lines.push(format!("{}: {}", t("Ports"), links.iter().map(|l| l.0.as_str()).collect::<Vec<_>>().join(", "))); }
    if let Some(st) = st {
        lines.push(format!("{}: {}  ·  {}: {} ({:.1}%)", t("CPU"), cpu_long(st.cpu, st.cores), t("Mem"), human_size(st.mem), st.mem_pct));
        lines.push(format!("{}: {}", t("PIDs"), st.pids));
        lines.push(format!("{}: {} / {}", t("Net in/out"), human_size(st.net.0), human_size(st.net.1)));
        lines.push(format!("{}: {} / {}", t("Disk r/w"), human_size(st.block.0), human_size(st.block.1)));
    }
    lines.join("\n")
}

/// Sum over running containers; used by group headers, the sidebar's pulse card and the System page.
#[derive(Default)]
pub struct Totals { pub cpu: f64, pub cores: u64, pub mem: u64, pub mem_limit: u64, pub pids: u64, pub net: (u64, u64), pub block: (u64, u64), pub n: usize }

pub fn totals<'a>(it: impl Iterator<Item = &'a Stat>) -> Totals {
    it.fold(Totals::default(), |mut t, s| {
        t.cpu += s.cpu;
        t.cores = t.cores.max(s.cores);
        t.mem += s.mem;
        t.mem_limit = t.mem_limit.max(s.mem_limit);
        t.pids += s.pids;
        t.net = (t.net.0 + s.net.0, t.net.1 + s.net.1);
        t.block = (t.block.0 + s.block.0, t.block.1 + s.block.1);
        t.n += 1;
        t
    })
}

fn btn(ui: &mut egui::Ui, text: &str, tip: &str) -> bool { action_s(ui, text, tip, Tone::Tint) }
fn danger(ui: &mut egui::Ui, text: &str, tip: &str) -> bool { action_s(ui, text, tip, Tone::Danger) }
fn primary(ui: &mut egui::Ui, text: &str, tip: &str) -> bool { action_s(ui, text, tip, Tone::Soft) }

/// A tab with no rows at all: say what is missing and, where the tab has a create action, offer it.
fn empty(ui: &mut egui::Ui, n: usize, icon: Icon, msg: &str, create: Option<(&str, &str, Act)>, act: &mut Option<Act>) -> bool {
    if n > 0 { return false; }
    empty_state(ui, icon, msg);
    if let Some((label, tip, a)) = create {
        ui.add_space(12.0);
        ui.vertical_centered(|ui| { if action(ui, label, tip, Tone::Primary) { *act = Some(a); } });
    }
    true
}

/// The filter hid every row of a list that does have rows.
fn no_match(ui: &mut egui::Ui, f: &str, n: usize) -> bool {
    let none = n == 0 && !f.is_empty();
    if none { empty_state(ui, Icon::Search, &tf!("Nothing matches “{filter}”", filter = f)); }
    none
}

fn short(id: &str) -> &str { &id[..12.min(id.len())] }

/// The segments above the container list. Running = State "running", so its count is the one in the sidebar; Failed = ended
/// with an error, or keeps restarting; Stopped = everything else at rest, paused ones included.
#[derive(Clone, Copy, PartialEq, Default, Debug)]
pub enum StateFilter { #[default] All, Running, Stopped, Failed }

impl StateFilter {
    const ALL: [Self; 4] = [Self::All, Self::Running, Self::Stopped, Self::Failed];

    fn name(self) -> &'static str {
        match self { Self::All => t("All"), Self::Running => t("Running"), Self::Stopped => t("Stopped"), Self::Failed => t("Failed") }
    }

    /// The one segment (other than All) a container counts under.
    fn of(c: &Value) -> Self {
        if s(c, "State") == "running" { Self::Running } else if failed(c) || s(c, "State") == "restarting" { Self::Failed } else { Self::Stopped }
    }

    fn matches(self, c: &Value) -> bool { self == Self::All || self == Self::of(c) }
}

fn state_items(rows: &[Value]) -> Vec<(String, Option<usize>)> {
    StateFilter::ALL.iter().map(|p| (p.name().to_string(), Some(rows.iter().filter(|c| p.matches(c)).count()))).collect()
}

/// All / Running / Stopped / Failed as one segmented control, each with its count.
pub fn pills(ui: &mut egui::Ui, rows: &[Value], cur: &mut StateFilter) {
    let at = StateFilter::ALL.iter().position(|p| p == cur).unwrap_or(0);
    if let Some(i) = segmented(ui, "state-pills", &state_items(rows), at) { *cur = StateFilter::ALL[i]; }
}

/// Width the state control needs, so the page can decide where the bulk bar goes.
pub fn pills_width(ui: &egui::Ui, rows: &[Value]) -> f32 { seg_width(ui, &state_items(rows), 12.0) }

/// Exit code of an exited container; None while it runs or was never started.
fn exit_code(c: &Value) -> Option<i64> {
    (s(c, "State") == "exited").then(|| c.get("ExitCode").and_then(Value::as_i64).unwrap_or(0))
}

/// Failed = exited with a code other than 0 or the stop/kill signals (137 = SIGKILL, 143 = SIGTERM).
fn failed(c: &Value) -> bool { exit_code(c).is_some_and(|x| ![0, 137, 143].contains(&x)) }

/// What is wrong with a container, the worst first: the text of the chip after its name and the chip's colour.
fn trouble(c: &Value, p: &Palette) -> Option<(String, Color32)> {
    if failed(c) { return exit_code(c).map(|x| (tf!("Exit {code}", code = x), p.danger)); }
    if health(c) == Some("unhealthy") { return Some((t("Unhealthy").into(), p.danger)); }
    match s(c, "State") { "restarting" => Some((t("Restarting").into(), p.warn)), "paused" => Some((t("Paused").into(), p.warn)), _ => None }
}

/// The status dot: the colour of the chip when there is one.
fn state_color(c: &Value, p: &Palette) -> Color32 {
    if let Some((_, col)) = trouble(c, p) { return col; }
    match s(c, "State") {
        "running" => p.running,
        "exited" | "stopped" | "created" => p.idle,
        _ => p.warn,
    }
}

fn shown<'a>(rows: &'a [Value], f: &'a str, text: impl Fn(&Value) -> String + 'a) -> impl Iterator<Item = &'a Value> {
    rows.iter().filter(move |r| f.is_empty() || text(r).to_lowercase().contains(f))
}

fn strings(v: &[String]) -> impl Iterator<Item = String> + '_ { v.iter().cloned() }

/// Why `new` cannot be `old`'s replacement name, by the Docker/Podman rule `^[a-zA-Z0-9][a-zA-Z0-9_.-]*$`; None: go ahead.
pub fn rename_problem(old: &str, new: &str) -> Option<&'static str> {
    let new = new.trim();
    let mut ch = new.chars();
    if new.is_empty() { Some(t("Enter a name")) }
    else if !ch.next().is_some_and(|c| c.is_ascii_alphanumeric()) || !ch.all(|c| c.is_ascii_alphanumeric() || "_.-".contains(c)) { Some(t("Use letters, digits, _ . - and start with a letter or digit")) }
    else if new == old { Some(t("That is already its name")) }
    else { None }
}

/// Hide-keys of a list ("c:" containers, "i:" images, "v:" volumes, "n:" networks): what `Act::Remove` hides while its Undo is open.
pub fn hide_keys(prefix: &str, ids: &[String]) -> Vec<String> { ids.iter().map(|i| format!("{prefix}{i}")).collect() }

/// `rows` without the ones a pending remove hides; `field` is the row's key ("Id", "Name"), `prefix` the list's (see `hide_keys`).
/// Borrowed as is when nothing is hidden.
pub fn without_pending<'a>(rows: &'a [Value], prefix: &str, field: &str, hidden: &HashSet<String>) -> std::borrow::Cow<'a, [Value]> {
    if hidden.is_empty() { return rows.into(); }
    rows.iter().filter(|r| !hidden.contains(&format!("{prefix}{}", s(r, field)))).cloned().collect::<Vec<_>>().into()
}

/// `rm -f -v`: anonymous volumes go with their container, since nothing else could find them by name later. Named volumes are kept.
pub fn rm_args(ids: &[String]) -> Vec<String> { ["rm", "-f", "-v"].map(String::from).into_iter().chain(strings(ids)).collect() }

// ---------- containers ----------

/// Compose project (podman or docker label) first, then pod name. Returns (key, label): the key is never translated,
/// because it names the group's collapsed state in the file eframe saves; the label is what the header shows.
fn group_of(c: &Value) -> Option<(String, String)> {
    let labels = c.get("Labels")?;
    for k in ["io.podman.compose.project", "com.docker.compose.project"] {
        if let Some(v) = labels.get(k).and_then(Value::as_str) { return Some((format!("project:{v}"), v.to_string())); }
    }
    let pod = s(c, "PodName");
    (!pod.is_empty()).then(|| (format!("pod:{pod}"), tf!("pod {pod}", pod = pod)))
}

/// What the filter searches: name, image, published ports (so 5432 finds the database) and the group's name.
fn container_text(c: &Value) -> String { format!("{} {} {} {}", first_name(c), s(c, "Image"), ports(c), group_of(c).map_or(String::new(), |g| g.1)) }

/// What the buttons for several containers act on: each one gets the ids it applies to and no other, because one id that
/// refuses the verb (`start` on a paused container) fails the whole command. `running` is the part of `stop` that can be paused.
#[derive(Debug, PartialEq, Default)]
pub struct Targets { pub all: Vec<String>, pub start: Vec<String>, pub stop: Vec<String>, pub resume: Vec<String>, pub running: Vec<String> }

impl Targets {
    fn of<'a>(rows: impl Iterator<Item = &'a Value>) -> Self {
        let mut t = Self::default();
        for c in rows {
            let (id, state) = (s(c, "Id"), s(c, "State"));
            for (on, list) in [(true, &mut t.all), (can_start(state), &mut t.start), (can_stop(state), &mut t.stop), (can_resume(state), &mut t.resume), (state == "running", &mut t.running)] {
                if on { list.push(id.to_string()); }
            }
        }
        t
    }
}

/// For the bulk bar: the selected containers that are also visible under the text filter and state pill.
/// `f` is the lower-cased filter text, as `containers` gets it.
pub fn bulk_targets(rows: &[Value], f: &str, state: StateFilter, selected: &HashSet<String>) -> Targets {
    Targets::of(shown(rows, f, container_text).filter(|c| state.matches(c) && selected.contains(s(c, "Id"))))
}

/// Forgets selected containers that a fresh list no longer has.
pub fn prune_selection(selected: &mut HashSet<String>, rows: &Value) {
    let ids: HashSet<&str> = rows.as_array().into_iter().flatten().map(|c| s(c, "Id")).collect();
    selected.retain(|id| ids.contains(id.as_str()));
}

/// Rows narrower than this move their secondary buttons into the ⋯ menu.
const COMPACT_W: f32 = 440.0;

/// "3 selected   Start  Resume  Stop  Remove  Clear". Laid out right-to-left, so call it inside a right-to-left layout.
/// Queuing an action ends the selection.
pub fn bulk_bar(ui: &mut egui::Ui, todo: &Targets, selected: &mut HashSet<String>, act: &mut Option<Act>) {
    let go = |ui: &mut egui::Ui, on: bool, text: &str, tip: &str, tone: Tone| ui.add_enabled_ui(on, |ui| action(ui, text, tip, tone)).inner;
    if go(ui, true, t("Clear"), t("Unselect everything"), Tone::Neutral) { selected.clear(); }
    if go(ui, !todo.all.is_empty(), t("Remove"), t("Remove the selected containers"), Tone::Danger) {
        *act = Some(Act::Remove(hide_keys("c:", &todo.all), rm_args(&todo.all), tf!("Removed {what}", what = n_containers(todo.all.len()))));
        selected.clear();
    }
    if go(ui, !todo.stop.is_empty(), t("Stop"), t("Stop the selected containers that are running"), Tone::Tint) {
        *act = Some(Act::Exec(cmd("stop", &todo.stop), tf!("Stopped {what}", what = n_containers(todo.stop.len()))));
        selected.clear();
    }
    if !todo.resume.is_empty() && go(ui, true, t("Resume"), t("Resume the selected containers that are paused"), Tone::Soft) {
        *act = Some(Act::Exec(cmd("unpause", &todo.resume), tf!("Resumed {what}", what = n_containers(todo.resume.len()))));
        selected.clear();
    }
    if go(ui, !todo.start.is_empty(), t("Start"), t("Start the selected containers that are stopped"), Tone::Soft) {
        *act = Some(Act::Exec(cmd("start", &todo.start), tf!("Started {what}", what = n_containers(todo.start.len()))));
        selected.clear();
    }
    ui.label(semi(tf!("{n} selected", n = todo.all.len()), 13.0));
}

/// `working` holds the ids of everything a command is running on right now.
#[allow(clippy::too_many_arguments)]
pub fn containers(ui: &mut egui::Ui, rows: &[Value], f: &str, state: StateFilter, stats: &Stats, working: &HashSet<String>, selected: &mut HashSet<String>, act: &mut Option<Act>) {
    if empty(ui, rows.len(), Icon::Containers, t("No containers yet."), Some((t("+ Run image"), t("Run a container from an image"), Act::Run(String::new()))), act) { return; }
    let mut order: Vec<String> = vec![];
    let mut groups: HashMap<String, (String, Vec<&Value>)> = HashMap::new();
    let mut singles: Vec<&Value> = vec![];
    let hits: Vec<&Value> = shown(rows, f, container_text).filter(|c| state.matches(c)).collect();
    // A segment hides rows too, so the note names it.
    if hits.is_empty() && state != StateFilter::All {
        empty_state(ui, Icon::Containers, &if f.is_empty() { tf!("No containers in “{state}”", state = state.name()) } else { tf!("No containers in “{state}” match “{filter}”", state = state.name(), filter = f) });
        return;
    }
    if no_match(ui, f, hits.len()) { return; }
    for c in hits {
        match group_of(c) {
            Some((key, label)) => {
                if !groups.contains_key(&key) { order.push(key.clone()); }
                groups.entry(key).or_insert_with(|| (label, vec![])).1.push(c);
            }
            None => singles.push(c),
        }
    }
    // A group of one is just a container; grouping starts at two.
    order.retain(|g| {
        let one = groups[g].1.len() < 2;
        if one { singles.extend(groups[g].1.iter().copied()); }
        !one
    });
    list_panel(ui, |ui| {
        for g in &order {
            let (label, members) = &groups[g];
            let total = if f.is_empty() && state == StateFilter::All { members.len() } else { rows.iter().filter(|c| group_of(c).is_some_and(|x| x.0 == *g)).count() };
            group(ui, g, label, members, total, stats, working, selected, act);
        }
        for c in singles { container_row(ui, c, stats, working, selected, act, 0.0); }
    });
}

/// `members` are the ones the filter and the segment let through, out of `total`. The actions reach only them, and say so.
#[allow(clippy::too_many_arguments)]
fn group(ui: &mut egui::Ui, key: &str, name: &str, members: &[&Value], total: usize, stats: &Stats, working: &HashSet<String>, selected: &mut HashSet<String>, act: &mut Option<Act>) {
    let p = pal_of(ui);
    let todo = Targets::of(members.iter().copied());
    let running = todo.running.len();
    // One colour when all members share it, else amber: a red one must not hide behind a green group.
    let color = state_color(members[0], &p);
    let color = if members.iter().all(|c| state_color(c, &p) == color) { color } else { p.warn };
    let part = members.len() < total;
    let sub = if part { tf!("{n} of {total} containers  ·  {running} running", n = members.len(), total = total, running = running) } else { tf!("{n} containers  ·  {running} running", n = total, running = running) };
    let busy = todo.all.iter().any(|id| working.contains(id));
    let live: Vec<&Stat> = members.iter().filter(|c| s(c, "State") == "running").filter_map(|c| stat_of(stats, s(c, "Id"))).collect();
    let tot = totals(live.iter().copied());
    // The key names the collapsed state in the file eframe saves, so it stays as it was.
    let mut state = egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), egui::Id::unique(("group", key)), false);
    let head = Row {
        dot: Some(color), glow: running > 0, chevron: Some(state.openness(ui.ctx())), height: 52.0,
        meters: (tot.n > 0).then(|| meters_of(tot.cpu, tot.cores, tot.mem, tot.mem as f64 / tot.mem_limit.max(1) as f64)),
        tip: (tot.n > 0).then(|| format!("{name}\n{sub}\n{}: {}  ·  {}: {}", t("CPU"), cpu_long(tot.cpu, tot.cores), t("Mem"), human_size(tot.mem))),
        ..Row::new(key, name, &sub)
    };
    let started = |act: &mut Option<Act>| *act = Some(Act::Exec(cmd("start", &todo.start), tf!("Started {what}", what = n_containers(todo.start.len()))));
    let resumed = |act: &mut Option<Act>| *act = Some(Act::Exec(cmd("unpause", &todo.resume), tf!("Resumed {what}", what = n_containers(todo.resume.len()))));
    let stopped = |act: &mut Option<Act>| *act = Some(Act::Exec(cmd("stop", &todo.stop), tf!("Stopped {what}", what = n_containers(todo.stop.len()))));
    let (start, resume, stop) = if part { (t("Start shown"), t("Resume shown"), t("Stop shown")) } else { (t("Start all"), t("Resume all"), t("Stop all")) };
    // Without room for the buttons, they move into the menu.
    let compact = ui.available_width() < COMPACT_W;
    let resp = paint_row(ui, head, |ui, hot| {
        run_buttons(ui, busy, |ui| {
            if compact { return; }
            if !todo.start.is_empty() && primary(ui, start, t("Start the stopped containers")) { started(act); }
            if !todo.resume.is_empty() && primary(ui, resume, t("Resume the paused containers")) { resumed(act); }
            if !todo.stop.is_empty() && btn(ui, stop, t("Stop the running containers")) { stopped(act); }
        });
        more(ui, key, hot, |ui| { ui.add_enabled_ui(!busy, |ui| {
            if compact {
                if !todo.start.is_empty() && item(ui, start, false) { started(act); }
                if !todo.resume.is_empty() && item(ui, resume, false) { resumed(act); }
                if !todo.stop.is_empty() && item(ui, stop, false) { stopped(act); }
            }
            if !todo.stop.is_empty() && item(ui, if part { t("Restart shown") } else { t("Restart all") }, false) {
                *act = Some(Act::Exec(cmd("restart", &todo.stop), tf!("Restarted {what}", what = n_containers(todo.stop.len()))));
            }
            if running > 0 && item(ui, if part { t("Pause shown") } else { t("Pause all") }, false) {
                *act = Some(Act::Exec(cmd("pause", &todo.running), tf!("Paused {what}", what = n_containers(running))));
            }
            if item(ui, if part { t("Remove shown") } else { t("Remove all") }, true) {
                *act = Some(Act::Remove(hide_keys("c:", &todo.all), rm_args(&todo.all), tf!("Removed {what}", what = n_containers(todo.all.len()))));
            }
        }); });
    });
    if resp.clicked() { state.toggle(ui); }
    state.store(ui.ctx());
    state.show_body_unindented(ui, |ui| {
        // The body is a ui of its own, so its first row takes itself for the panel's first and draws no divider.
        divider(ui, 14.0);
        for c in members { container_row(ui, c, stats, working, selected, act, 22.0); }
    });
}

fn container_row(ui: &mut egui::Ui, c: &Value, stats: &Stats, working: &HashSet<String>, selected: &mut HashSet<String>, act: &mut Option<Act>, indent: f32) {
    let p = pal_of(ui);
    let (id, state, name) = (s(c, "Id").to_string(), s(c, "State"), first_name(c));
    let links = port_items(c);
    let started = c.get("StartedAt").and_then(Value::as_i64).unwrap_or(0);
    // A failed one has its exit code as a red chip; the others keep it in the text.
    let code = exit_code(c).filter(|_| !failed(c)).map_or(String::new(), |code| tf!("Exited ({code})", code = code));
    let when = if state == "running" && started > 0 { tf!("up {time}", time = since(started)) } else {
        let time = ago(c.get("Created").and_then(Value::as_i64).unwrap_or(0));
        if time.is_empty() { time } else { tf!("created {time}", time = time) }
    };
    let sub = dots(&[&code, s(c, "Image"), &when]);
    let busy = working.contains(&id);
    let st = if state == "running" { stat_of(stats, &id) } else { None };
    // Without room for the icon buttons, Logs and Shell move into the menu.
    let compact = ui.available_width() < COMPACT_W;
    let mut on = selected.contains(&id);
    let row = Row {
        dot: Some(state_color(c, &p)), glow: state == "running", check: Some(&mut on), indent,
        chip: trouble(c, &p),
        ports: &links,
        meters: st.map(|st| meters_of(st.cpu, st.cores, st.mem, st.mem_pct / 100.0)),
        tip: Some(container_tip(&name, &sub, &links, health(c), st)),
        height: 56.0,
        ..Row::new(&id, &name, &sub)
    };
    let one = std::slice::from_ref(&id);
    paint_row(ui, row, |ui, hot| {
        run_buttons(ui, busy, |ui| {
            if can_stop(state) && btn(ui, t("Stop"), "") { *act = Some(Act::Exec(cmd("stop", one), tf!("Stopped {name}", name = name))); }
            if can_resume(state) && primary(ui, t("Resume"), "") { *act = Some(Act::Exec(cmd("unpause", one), tf!("Resumed {name}", name = name))); }
            if can_start(state) && primary(ui, t("Start"), "") { *act = Some(Act::Exec(cmd("start", one), tf!("Started {name}", name = name))); }
        });
        if !compact && icon_button(ui, Icon::Logs, t("Show logs"), hot) { *act = Some(Act::Logs(id.clone(), name.clone())); }
        if !compact && state == "running" && ui.add_enabled_ui(!busy, |ui| icon_button(ui, Icon::Shell, t("Open a shell in this container"), hot)).inner { *act = Some(Act::Shell(id.clone())); }
        more(ui, &id, hot, |ui| {
            if compact {
                if item(ui, t("Logs"), false) { *act = Some(Act::Logs(id.clone(), name.clone())); }
                if state == "running" && !busy && item(ui, t("Shell"), false) { *act = Some(Act::Shell(id.clone())); }
            }
            if item(ui, t("Info"), false) { *act = Some(Act::Inspect(name.clone(), cmd("inspect", one))); }
            ui.add_enabled_ui(!busy, |ui| {
                if can_stop(state) && item(ui, t("Restart"), false) { *act = Some(Act::Exec(cmd("restart", one), tf!("Restarted {name}", name = name))); }
                if state == "running" && item(ui, t("Pause"), false) { *act = Some(Act::Exec(cmd("pause", one), tf!("Paused {name}", name = name))); }
                if item(ui, t("Rename"), false) { *act = Some(Act::Rename(id.clone(), name.clone())); }
                if item(ui, t("Remove"), true) { *act = Some(Act::Remove(hide_keys("c:", one), rm_args(one), tf!("Removed {name}", name = name))); }
            });
        });
    });
    if on != selected.contains(&id) { if on { selected.insert(id); } else { selected.remove(&id); } }
}

// ---------- other tabs ----------

/// The ghost red × that removes a row's item.
fn remove_icon(ui: &mut egui::Ui, hot: bool, tip: &str) -> bool { icon_resp(ui, Icon::Close, hot, true).on_hover_text(tip).clicked() }

pub fn images(ui: &mut egui::Ui, rows: &[Value], f: &str, hidden: &HashSet<String>, act: &mut Option<Act>) {
    if empty(ui, rows.len(), Icon::Images, t("No images yet."), Some((t("Pull image"), t("Download an image"), Act::Ask(Ask::Pull))), act) { return; }
    // podman lists an image once per tag; show one row per tag, each image once.
    let mut seen = std::collections::HashSet::new();
    let tags: Vec<(&Value, String)> = rows
        .iter()
        .filter(|i| seen.insert(s(i, "Id")))
        .flat_map(|i| {
            let n: Vec<String> = i.get("Names").and_then(Value::as_array).map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
            (if n.is_empty() { vec!["<none>".to_string()] } else { n }).into_iter().map(move |name| (i, name))
        })
        // An id only from its start, as one pastes it: any two letters turn up somewhere in 64 hex digits.
        .filter(|(i, name)| f.is_empty() || name.to_lowercase().contains(f) || s(i, "Id").starts_with(f.trim_start_matches("sha256:")))
        // A pending remove names the tag, or the id of an untagged image (see `target` below).
        .filter(|(i, name)| !hidden.contains(&format!("i:{}", if name == "<none>" { s(i, "Id") } else { name.as_str() })))
        .collect();
    if no_match(ui, f, tags.len()) { return; }
    list_panel(ui, |ui| for (i, name) in tags {
        let id = s(i, "Id").to_string();
        let sub = dots(&[short(&id), &human_size(i.get("Size").and_then(Value::as_u64).unwrap_or(0)), &ago(i.get("Created").and_then(Value::as_i64).unwrap_or(0))]);
        // Remove by name when there is one: removing by id would delete every tag of the image.
        let target = if name == "<none>" { id.clone() } else { name.clone() };
        let what = if name == "<none>" { short(&id).to_string() } else { name.clone() };
        row(ui, &target, &name, &sub, |ui, hot| {
            if primary(ui, t("Run"), t("Run a container from this image")) { *act = Some(Act::Run(target.clone())); }
            if icon_button(ui, Icon::Info, t("Inspect"), hot) { *act = Some(Act::Inspect(name.clone(), vec!["image".into(), "inspect".into(), id.clone()])); }
            if remove_icon(ui, hot, t("Remove image")) { *act = Some(Act::Remove(hide_keys("i:", std::slice::from_ref(&target)), vec!["rmi".into(), target.clone()], tf!("Removed image {name}", name = what))); }
        });
    });
}

pub fn volumes(ui: &mut egui::Ui, rows: &[Value], f: &str, act: &mut Option<Act>) {
    if empty(ui, rows.len(), Icon::Volumes, t("No volumes yet."), Some((t("+ New volume"), t("Create a volume"), Act::Ask(Ask::Volume))), act) { return; }
    let hits: Vec<&Value> = shown(rows, f, |v| s(v, "Name").to_string()).collect();
    if no_match(ui, f, hits.len()) { return; }
    list_panel(ui, |ui| for v in hits {
        let name = s(v, "Name").to_string();
        let place = dots(&[s(v, "Driver"), s(v, "Mountpoint")]);
        // Sizes come from one `system df -v`; without them (it failed, or has no row for this volume) only the place is shown.
        let sub = match (v["UsedSize"].as_u64(), v["UsedBy"].as_u64()) {
            (Some(size), Some(n)) => tf!("{size}  ·  used by {n}  ·  {place}", size = human_size(size), n = n, place = place),
            _ => place,
        };
        row(ui, &name, &name, &sub, |ui, hot| {
            if icon_button(ui, Icon::Info, t("Inspect"), hot) { *act = Some(Act::Inspect(name.clone(), vec!["volume".into(), "inspect".into(), name.clone()])); }
            if remove_icon(ui, hot, t("Remove volume")) { *act = Some(Act::Remove(hide_keys("v:", std::slice::from_ref(&name)), vec!["volume".into(), "rm".into(), name.clone()], tf!("Removed volume {name}", name = name))); }
        });
    });
}

/// Networks every engine creates itself and refuses to remove.
const BUILT_IN_NETWORKS: [&str; 5] = ["podman", "bridge", "host", "none", "nat"];

pub fn networks(ui: &mut egui::Ui, rows: &[Value], f: &str, act: &mut Option<Act>) {
    if empty(ui, rows.len(), Icon::Networks, t("No networks yet."), Some((t("+ New network"), t("Create a network"), Act::Ask(Ask::Network))), act) { return; }
    let hits: Vec<&Value> = shown(rows, f, |n| s(n, "name").to_string()).collect();
    if no_match(ui, f, hits.len()) { return; }
    list_panel(ui, |ui| for n in hits {
        let name = s(n, "name").to_string();
        let sub = dots(&[s(n, "driver"), n.pointer("/subnets/0/subnet").and_then(Value::as_str).unwrap_or(t("no subnet"))]);
        // Docker allows two networks of one name.
        row(ui, &format!("{} {name}", s(n, "id")), &name, &sub, |ui, hot| {
            if icon_button(ui, Icon::Info, t("Inspect"), hot) { *act = Some(Act::Inspect(name.clone(), vec!["network".into(), "inspect".into(), name.clone()])); }
            if BUILT_IN_NETWORKS.contains(&name.as_str()) { ui.add_space(30.0); } // keeps the Info icons in one column
            else if remove_icon(ui, hot, t("Remove network")) { *act = Some(Act::Remove(hide_keys("n:", std::slice::from_ref(&name)), vec!["network".into(), "rm".into(), name.clone()], tf!("Removed network {name}", name = name))); }
        });
    });
}

pub fn pods(ui: &mut egui::Ui, rows: &[Value], f: &str, working: &HashSet<String>, act: &mut Option<Act>) {
    if empty(ui, rows.len(), Icon::Pods, &tf!("No pods yet. Create one with {cli} pod create.", cli = engine().cli()), None, act) { return; }
    let hits: Vec<&Value> = shown(rows, f, |p| s(p, "Name").to_string()).collect();
    if no_match(ui, f, hits.len()) { return; }
    let p = pal_of(ui);
    list_panel(ui, |ui| for pod in hits {
        let (id, st, name) = (s(pod, "Id").to_string(), s(pod, "Status"), s(pod, "Name").to_string());
        let busy = working.contains(&id);
        let n = pod.get("Containers").and_then(Value::as_array).map_or(0, Vec::len);
        let color = match st { "Running" => p.running, "Exited" | "Stopped" | "Created" => p.idle, _ => p.warn };
        let run = |verb: &str| vec!["pod".to_string(), verb.into(), id.clone()];
        paint_row(ui, Row { dot: Some(color), glow: st == "Running", ..Row::new(&id, &name, &dots(&[st, &n_containers(n)])) }, |ui, hot| {
            run_buttons(ui, busy, |ui| match st {
                "Running" => if btn(ui, t("Stop"), "") { *act = Some(Act::Exec(run("stop"), tf!("Stopped pod {name}", name = name))); },
                "Paused" => if primary(ui, t("Resume"), "") { *act = Some(Act::Exec(run("unpause"), tf!("Resumed pod {name}", name = name))); },
                // Degraded too: `pod start` starts the members that are down.
                _ => if primary(ui, t("Start"), "") { *act = Some(Act::Exec(run("start"), tf!("Started pod {name}", name = name))); },
            });
            more(ui, &id, hot, |ui| { ui.add_enabled_ui(!busy, |ui| {
                if st == "Degraded" && item(ui, t("Stop"), false) { *act = Some(Act::Exec(run("stop"), tf!("Stopped pod {name}", name = name))); }
                if matches!(st, "Running" | "Degraded") && item(ui, t("Restart"), false) { *act = Some(Act::Exec(run("restart"), tf!("Restarted pod {name}", name = name))); }
                if item(ui, t("Remove"), true) { *act = Some(Act::Confirm(tf!("Remove pod {name} and its containers?", name = name), vec!["pod".into(), "rm".into(), "-f".into(), id.clone()], tf!("Removed pod {name}", name = name), t("Remove").into())); }
            }); });
        });
    });
}

pub fn machines(ui: &mut egui::Ui, rows: &[Value], working: &HashSet<String>, act: &mut Option<Act>) {
    if empty(ui, rows.len(), Icon::Machines, t("No machines yet."), Some((t("+ New machine"), t("Create a Podman virtual machine"), Act::NewMachine)), act) { return; }
    let p = pal_of(ui);
    list_panel(ui, |ui| for m in rows {
        let name = s(m, "Name").trim_end_matches('*').to_string();
        let up = m.get("Running").and_then(Value::as_bool).unwrap_or(false);
        let bytes = |k| s(m, k).parse::<u64>().unwrap_or(0);
        let sub = tf!("{vm}  ·  {cpus} CPUs  ·  {mem} memory  ·  {disk} disk", vm = s(m, "VMType"), cpus = m.get("CPUs").and_then(Value::as_u64).unwrap_or(0), mem = human_size(bytes("Memory")), disk = human_size(bytes("DiskSize")));
        let busy = working.contains(&name);
        paint_row(ui, Row { dot: Some(if up { p.running } else { p.idle }), glow: up, ..Row::new(&name, &name, &sub) }, |ui, hot| {
            run_buttons(ui, busy, |ui| if up {
                if danger(ui, t("Stop"), t("Stop the machine (stops all its containers)")) { *act = Some(Act::Confirm(tf!("Stop machine {name}? Every container in it stops.", name = name), vec!["machine".into(), "stop".into(), name.clone()], tf!("Stopped machine {name}", name = name), t("Stop").into())); }
            } else if primary(ui, t("Start"), "") { *act = Some(Act::Exec(vec!["machine".into(), "start".into(), name.clone()], tf!("Started machine {name}", name = name))); });
            if ui.add_enabled_ui(!busy, |ui| remove_icon(ui, hot, t("Delete the machine and everything inside it"))).inner {
                *act = Some(Act::Confirm(tf!("Delete machine {name}? Every container, image and volume inside it is lost for good.", name = name), vec!["machine".into(), "rm".into(), "-f".into(), name.clone()], tf!("Deleted machine {name}", name = name), t("Delete").into()));
            }
        });
    });
}

// ---------- the sidebar's pulse card ----------

/// In place of a number that is not known.
const DASH: &str = "–";

pub const PULSE_FULL: f32 = 130.0;
pub const PULSE_COMPACT: f32 = 66.0;

/// Live CPU and memory of the running containers, with a CPU sparkline. `height` is `PULSE_FULL` or `PULSE_COMPACT`
/// (no sparkline); the rest, procs / net / disk, is in its hover text. `running` is the list's own count (stats also cover
/// paused containers); None while it is not known yet, or the engine cannot be reached. A number that is not known is a dash
/// in its usual place.
pub fn pulse(ui: &mut egui::Ui, tot: &Totals, running: Option<usize>, hist: &VecDeque<(f64, u64)>, height: f32) {
    let p = pal_of(ui);
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    ui.painter().rect(r, 12.0, p.surface, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
    let (l, rt) = (r.left() + 12.0, r.right() - 12.0);
    let pt = ui.painter().clone();
    let live = tot.n > 0 && running.is_some_and(|n| n > 0);
    let head = match running { Some(0) => t("Nothing running").to_string(), Some(n) => tf!("{n} running", n = n), None => tf!("{n} running", n = DASH) };
    let (cpu, mem) = if live { (cpu_text(tot.cpu), human_size(tot.mem)) } else { (DASH.into(), DASH.into()) };
    pt.circle_filled(pos2(l + 3.5, r.top() + 18.0), 3.5, if running.is_some_and(|n| n > 0) { p.running } else { p.idle });
    pt.text(pos2(l + 12.0, r.top() + 18.0), egui::Align2::LEFT_CENTER, &head, FontId::proportional(12.0), p.muted);
    let big = pt.layout_no_wrap(cpu, strong(20.0), p.text);
    let by = r.top() + 30.0;
    let bh = big.size().y;
    pt.galley(pos2(l, by), big, p.text);
    let side = if height >= PULSE_FULL { t("CPU").to_string() } else { mem.clone() };
    pt.text(pos2(rt, by + bh - 4.0), egui::Align2::RIGHT_BOTTOM, side, FontId::proportional(12.0), p.muted);
    if height >= PULSE_FULL {
        let chart = Rect::from_min_max(pos2(l, by + bh + 6.0), pos2(rt, r.bottom() - 30.0));
        let cpu: Vec<f64> = hist.iter().map(|h| h.0).collect();
        let max = cpu.iter().cloned().fold(10.0, f64::max);
        if cpu.len() > 1 && running.is_some() {
            let n = (cpu.len() - 1) as f32;
            let pts: Vec<egui::Pos2> = cpu.iter().enumerate().map(|(i, v)| pos2(chart.left() + chart.width() * i as f32 / n, chart.bottom() - 1.0 - (chart.height() - 3.0) * (*v / max).clamp(0.0, 1.0) as f32)).collect();
            icons::area(&pt, &pts, chart.bottom(), p.accent, 0.22, 1.6);
        }
        pt.text(pos2(l, r.bottom() - 16.0), egui::Align2::LEFT_CENTER, t("Mem"), FontId::proportional(12.0), p.muted);
        pt.text(pos2(rt, r.bottom() - 16.0), egui::Align2::RIGHT_CENTER, if live { format!("{mem} / {}", human_size(tot.mem_limit)) } else { mem }, FontId::proportional(12.0), p.text);
    }
    if !live { return; }
    resp.on_hover_ui(|ui| {
        for (k, v) in [
            (t("running"), running.unwrap_or(0).to_string()), (t("cpu"), cpu_long(tot.cpu, tot.cores)), (t("mem"), format!("{} / {}", human_size(tot.mem), human_size(tot.mem_limit))),
            (t("procs"), tot.pids.to_string()), (t("net in/out"), format!("{} / {}", human_size(tot.net.0), human_size(tot.net.1))),
            (t("disk r/w"), format!("{} / {}", human_size(tot.block.0), human_size(tot.block.1))),
        ] { ui.label(format!("{k}: {v}")); }
    });
}

// ---------- system ----------

fn bar(ui: &mut egui::Ui, frac: f64, color: Color32) {
    let p = pal_of(ui);
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 6.0), Sense::hover());
    ui.painter().rect_filled(r, 3.0, p.border);
    let mut f = r;
    f.set_width((r.width() * frac.clamp(0.0, 1.0) as f32).max(if frac > 0.0 { 6.0 } else { 0.0 }));
    ui.painter().rect_filled(f, 3.0, color);
}

/// A label, its value on the right, and a 6 px bar coloured by load.
fn load_meter(ui: &mut egui::Ui, label: &str, value: &str, frac: f64) {
    let p = pal_of(ui);
    ui.horizontal(|ui| {
        ui.label(label);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| ui.label(RichText::new(value).color(p.muted)));
    });
    bar(ui, frac, p.load(frac));
}

/// A history chart: title on the left, the current value (18 semibold) on the right, the line over a faded area.
fn spark(ui: &mut egui::Ui, title: &str, now: &str, vals: &[f64], max: f64, color: Color32) {
    let p = pal_of(ui);
    ui.horizontal(|ui| {
        ui.label(RichText::new(title).color(p.muted));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| ui.label(semi(now, 18.0)));
    });
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 64.0), Sense::hover());
    for i in 1..4 { ui.painter().hline(r.x_range(), r.bottom() - r.height() * i as f32 / 4.0, Stroke::new(1.0, Palette::tint(p.border, 0.5))); }
    if vals.len() > 1 {
        let n = (vals.len() - 1) as f32;
        let pts: Vec<egui::Pos2> = vals.iter().enumerate().map(|(i, v)| pos2(r.left() + r.width() * i as f32 / n, r.bottom() - 2.0 - (r.height() - 4.0) * (*v / max).clamp(0.0, 1.0) as f32)).collect();
        icons::area(ui.painter(), &pts, r.bottom(), color, 0.22, 1.8);
    }
}

/// A padded block inside a section panel.
fn padded<R>(ui: &mut egui::Ui, body: impl FnOnce(&mut egui::Ui) -> R) -> R {
    egui::Frame::new().inner_margin(egui::Margin::symmetric(16, 12)).show(ui, |ui| { ui.set_width(ui.available_width()); body(ui) }).inner
}

/// Key / value pairs, values in a second column that wraps in a narrow window.
fn kv(ui: &mut egui::Ui, id: &str, rows: &[(&str, String)]) {
    let p = pal_of(ui);
    padded(ui, |ui| {
        let keys = rows.iter().map(|(k, _)| text_w(ui, k, FontId::proportional(13.5))).fold(0.0, f32::max);
        let room = (ui.available_width() - keys - 28.0).max(80.0);
        egui::Grid::new(id).num_columns(2).spacing([28.0, 8.0]).show(ui, |ui| {
            for (k, v) in rows {
                ui.label(RichText::new(*k).color(p.muted));
                ui.scope(|ui| { ui.set_max_width(room); ui.add(egui::Label::new(v).wrap()); });
                ui.end_row();
            }
        });
    });
}

pub fn system(ui: &mut egui::Ui, data: Option<&Value>, stats: &Stats, running: Option<usize>, hist: &VecDeque<(f64, u64)>, act: &mut Option<Act>) {
    let p = pal_of(ui);
    let Some(d) = data else { loading(ui); return; };
    let host = &d["info"]["host"];
    let n = |k: &str| host[k].as_u64().unwrap_or(0);
    let (cores, mem_total, mem_avail, swap_total, swap_free) = (n("cpus"), n("memTotal"), n("memAvailable"), n("swapTotal"), n("swapFree"));
    let known = |on: bool, text: String| if on { text } else { DASH.to_string() };
    let or_dash = |v: &Value| v.as_str().filter(|x| !x.is_empty()).unwrap_or(DASH).to_string();

    // "podman version 6.2.1", "Docker version 29.1.0, build abc" -> the number part.
    let version = or_dash(&d["version"]);
    let version = version.split_once(" version ").map_or(version.as_str(), |v| v.1).split(',').next().unwrap_or("").to_string();
    let uptime = host["uptime"].as_str().map(|u| u.split(" (").next().unwrap_or(u).to_string());
    // Docker's name for the system can already end in its version.
    let (distro, release) = (or_dash(&host["distribution"]["distribution"]), host["distribution"]["version"].as_str().unwrap_or(""));
    let distro = if distro.contains(release) { distro } else { format!("{distro} {release}") };
    section(ui, t("Engine"), |ui| {
        let mut rows = vec![
            (engine().label(), version),
            (t("Runtime"), format!("{} · cgroups {}", or_dash(&host["ociRuntime"]["name"]), or_dash(&host["cgroupVersion"]))),
            (t("System"), format!("{distro} · {} · {}", or_dash(&host["arch"]), or_dash(&host["kernel"]))),
            (t("Storage"), or_dash(&d["info"]["store"]["graphRoot"])),
        ];
        if let Some(u) = uptime { rows.insert(3, (t("Uptime"), u)); }
        kv(ui, "engine", &rows);
        if crate::podman::is_wsl() {
            divider(ui, 16.0);
            padded(ui, |ui| { if action(ui, t("Stop WSL distro"), t("Stop the distro the engine runs in, and its containers"), Tone::Danger) { *act = Some(Act::StopWsl); } });
        }
    });

    // Docker and nerdctl report totals only (no free memory, CPU load or uptime): plain numbers instead of meters.
    let live = host.get("memAvailable").is_some();
    section(ui, if live { t("Podman VM resources") } else { t("Engine resources") }, |ui| {
        if !live {
            kv(ui, "res", &[(t("CPU cores"), known(cores > 0, cores.to_string())), (t("Memory"), known(mem_total > 0, human_size(mem_total)))]);
            return;
        }
        padded(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            let busy = host["cpuUtilization"]["idlePercent"].as_f64().map(|idle| 100.0 - idle);
            load_meter(ui, &tf!("CPU · {cores} cores", cores = known(cores > 0, cores.to_string())), &busy.map_or(DASH.into(), |b| tf!("{pct}% busy", pct = format!("{b:.1}"))), busy.unwrap_or(0.0) / 100.0);
            ui.add_space(6.0);
            let used = mem_total.saturating_sub(mem_avail);
            load_meter(ui, t("Memory"), &tf!("{used} of {total}", used = human_size(used), total = human_size(mem_total)), used as f64 / mem_total.max(1) as f64);
            if swap_total > 0 {
                ui.add_space(6.0);
                let su = swap_total.saturating_sub(swap_free);
                load_meter(ui, t("Swap"), &tf!("{used} of {total}", used = human_size(su), total = human_size(swap_total)), su as f64 / swap_total as f64);
            }
        });
    });

    let tot = totals(stats.values());
    // With nothing running the zeros are real; without stats while something runs they would be made up.
    let have = tot.n > 0 || running == Some(0);
    section(ui, t("Containers right now"), |ui| {
        let limit = tot.mem_limit.max(mem_total);
        kv(ui, "totals", &[
            (t("Running"), running.map_or(DASH.into(), |n| n.to_string())),
            (t("CPU"), known(have, cpu_long(tot.cpu, cores))),
            (t("Memory"), known(have, if limit > 0 { tf!("{used} of {total}", used = human_size(tot.mem), total = human_size(limit)) } else { human_size(tot.mem) })),
            (t("Processes"), known(have, tot.pids.to_string())),
            (t("Network in / out"), known(have, format!("{} / {}", human_size(tot.net.0), human_size(tot.net.1)))),
            (t("Disk read / write"), known(have, format!("{} / {}", human_size(tot.block.0), human_size(tot.block.1)))),
        ]);
        divider(ui, 16.0);
        padded(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            let cpu: Vec<f64> = hist.iter().map(|h| h.0).collect();
            let mem: Vec<f64> = hist.iter().map(|h| h.1 as f64).collect();
            let cmax = cpu.iter().cloned().fold(10.0, f64::max);
            let mmax = mem.iter().cloned().fold(64.0e6, f64::max);
            spark(ui, t("CPU history"), &known(have, cpu_text(tot.cpu)), &cpu, cmax, p.accent);
            ui.add_space(8.0);
            spark(ui, t("Memory history"), &known(have, human_size(tot.mem)), &mem, mmax, p.mem);
        });
    });

    section(ui, t("Disk usage"), |ui| {
        padded(ui, |ui| {
            if let Some(e) = d["df_error"].as_str() {
                ui.label(RichText::new(tf!("Sizes are not available: {error}", error = e.lines().next().unwrap_or(""))).color(p.muted));
                return;
            }
            let Some(df) = d["df"].as_array() else {
                ui.horizontal(|ui| waiting(ui, t("Reading sizes…")));
                return;
            };
            // An older nerdctl has no `system df`.
            if df.is_empty() { ui.label(RichText::new(t("This engine does not report sizes.")).color(p.muted)); return; }
            egui::ScrollArea::horizontal().id_salt("df").show(ui, |ui| egui::Grid::new("df").spacing([28.0, 8.0]).min_col_width(60.0).show(ui, |ui| {
                let right = |ui: &mut egui::Ui, text: RichText| { ui.with_layout(Layout::right_to_left(Align::Center), |ui| ui.label(text)); };
                ui.label("");
                for h in [t("In use / total"), t("Size"), t("Reclaimable")] { right(ui, RichText::new(h).size(12.0).color(p.muted)); }
                ui.end_row();
                let num = |v: &Value| v.as_u64().map_or(DASH.into(), |n| n.to_string());
                for r in df {
                    ui.label(semi(s(r, "Type"), 13.5));
                    right(ui, RichText::new(format!("{} / {}", num(&r["Active"]), num(&r["Total"]))));
                    right(ui, RichText::new(r["RawSize"].as_u64().map_or(DASH.into(), human_size)));
                    right(ui, RichText::new(or_dash(&r["Reclaimable"])));
                    ui.end_row();
                }
            }));
        });
    });

    ui.label(semi(t("Clean up"), 13.0));
    ui.add_space(4.0);
    // Podman keeps no build cache of its own: its layers are images.
    let cache = (engine() != Engine::Podman).then(|| (t("Remove build cache"), t("Leftovers of image builds. The next build can take longer."), t("Remove the build cache?"), vec!["builder", "prune", "-f"], t("Removed the build cache")));
    list_panel(ui, |ui| for (label, what, msg, args, done) in [
        (t("Remove stopped containers"), t("Containers that exited or never started. Their volumes stay."), t("Remove all stopped containers?"), vec!["container", "prune", "-f"], t("Removed stopped containers")),
        (t("Remove unused images"), t("Images no container uses, tagged ones too."), t("Remove all unused images?"), vec!["image", "prune", "-a", "-f"], t("Removed unused images")),
        (t("Remove unused networks"), t("Networks no container uses, except the built-in ones."), t("Remove every network no container uses?"), vec!["network", "prune", "-f"], t("Removed unused networks")),
        (t("Remove unused volumes"), t("Volumes no container uses, named ones too, and their data."), t("Remove every volume no container uses, named ones too? Their data is deleted for good."), vec!["volume", "prune", "-a", "-f"], t("Removed unused volumes")),
    ].into_iter().chain(cache) {
        row(ui, args[0], label, what, |ui, _| {
            if danger(ui, t("Clean up"), "") { *act = Some(Act::Confirm(msg.into(), args.iter().map(|a| a.to_string()).collect(), done.into(), t("Clean up").into())); }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Every non-ASCII character in the interface's string literals must exist in egui's bundled font,
    /// or it is drawn as an empty box (as ⋯, ☀ and 🌙 were).
    #[test]
    fn interface_symbols_exist_in_the_font() {
        use eframe::egui::{epaint::text::{Fonts, TextOptions}, FontDefinitions, FontFamily};
        let mut fonts = Fonts::new(TextOptions::default(), FontDefinitions::default());
        let have = fonts.with_pixels_per_point(1.0).characters(&FontFamily::Proportional).clone();
        let mut missing = vec![];
        for f in ["main.rs", "views.rs", "podman.rs", "tray.rs", "login.rs"] {
            let src = std::fs::read_to_string(format!("{}/src/{f}", env!("CARGO_MANIFEST_DIR"))).unwrap();
            for line in src.lines().take_while(|l| !l.starts_with("#[cfg(test)]")) {
                let (mut in_str, mut prev) = (false, ' ');
                for (i, c) in line.char_indices() {
                    if c == '"' && prev != '\\' { in_str = !in_str; }
                    else if !in_str && line[i..].starts_with("//") { break; }
                    else if in_str && !c.is_ascii() && !have.contains_key(&c) { missing.push(format!("{f}: {c} U+{:04X}", c as u32)); }
                    prev = c;
                }
            }
        }
        assert!(missing.is_empty(), "not in the font: {missing:?}");
    }

    #[test]
    fn filter_finds_a_container_by_port() {
        let c = json!({ "Names": ["web"], "Image": "nginx", "Ports": [{ "host_port": 18090, "container_port": 80, "range": 3, "protocol": "tcp" }, { "host_port": 5432, "container_port": 5432 }] });
        let hit = |f: &str| shown(std::slice::from_ref(&c), f, container_text).count() == 1;
        assert!(hit("5432") && hit("18090") && hit("web") && hit("nginx") && !hit("9999"));
    }

    #[test]
    fn bulk_actions_reach_only_selected_visible_containers() {
        let c = |id: &str, name: &str, state: &str| json!({ "Id": id, "Names": [name], "Image": "img", "State": state, "ExitCode": 0 });
        let rows = [c("1", "web", "running"), c("2", "web-old", "exited"), c("3", "db", "running"), c("4", "db-old", "exited"), c("5", "cache", "exited")];
        let sel = |ids: &[&str]| ids.iter().map(|i| i.to_string()).collect::<HashSet<String>>();
        let ids = |v: &[&str]| v.iter().map(|i| i.to_string()).collect::<Vec<String>>();
        // Every state goes to the verb the engine accepts for it, and `removing` and `dead` to none but Remove.
        let odd = [c("6", "p", "paused"), c("7", "r", "restarting"), c("8", "n", "created"), c("9", "x", "removing"), c("10", "d", "dead"), c("11", "u", "running")];
        let odd = bulk_targets(&odd, "", StateFilter::All, &sel(&["6", "7", "8", "9", "10", "11"]));
        assert_eq!(odd, Targets { all: ids(&["6", "7", "8", "9", "10", "11"]), start: ids(&["8"]), stop: ids(&["7", "11"]), resume: ids(&["6"]), running: ids(&["11"]) });
        // Everything selected, nothing hidden: running ones to stop, the rest to start, all to remove.
        let all = bulk_targets(&rows, "", StateFilter::All, &sel(&["1", "2", "3", "4", "5"]));
        assert_eq!((all.all, all.start, all.stop), (ids(&["1", "2", "3", "4", "5"]), ids(&["2", "4", "5"]), ids(&["1", "3"])));
        // The text filter hides 3, 4 and 5: selected but untouched, and not counted.
        let web = bulk_targets(&rows, "web", StateFilter::All, &sel(&["1", "2", "3", "5"]));
        assert_eq!((web.all, web.start, web.stop), (ids(&["1", "2"]), ids(&["2"]), ids(&["1"])));
        // The Running pill hides the stopped ones the same way.
        let run = bulk_targets(&rows, "", StateFilter::Running, &sel(&["1", "2", "4"]));
        assert_eq!((run.all, run.start, run.stop), (ids(&["1"]), vec![], ids(&["1"])));
        // Only stopped selected: nothing to stop. Nothing selected: nothing at all.
        assert!(bulk_targets(&rows, "", StateFilter::All, &sel(&["2", "5"])).stop.is_empty());
        assert_eq!(bulk_targets(&rows, "", StateFilter::All, &sel(&[])), Targets::default());
        // A refresh drops ids that are gone.
        let mut s = sel(&["1", "9"]);
        prune_selection(&mut s, &json!(rows));
        assert_eq!(s, sel(&["1"]));
    }

    #[test]
    fn pending_removes_are_hidden_from_their_own_list_only() {
        let rows = [json!({ "Id": "a", "Name": "a" }), json!({ "Id": "b", "Name": "b" })];
        let hide = |ks: &[&str]| ks.iter().map(|k| k.to_string()).collect::<HashSet<String>>();
        let left = |h: &HashSet<String>, prefix: &str, field: &str| without_pending(&rows, prefix, field, h).iter().map(|r| s(r, "Id").to_string()).collect::<Vec<_>>();
        assert_eq!(left(&hide(&[]), "c:", "Id"), ["a", "b"]);
        assert_eq!(left(&hide(&["c:a"]), "c:", "Id"), ["b"]);
        assert_eq!(left(&hide(&["c:a", "c:b"]), "c:", "Id"), Vec::<String>::new());
        // A volume or network of the same name does not hide the container; the field is the list's own.
        assert_eq!(left(&hide(&["v:a", "n:b"]), "c:", "Id"), ["a", "b"]);
        assert_eq!(left(&hide(&["v:b"]), "v:", "Name"), ["a"]);
        assert_eq!(hide_keys("c:", &["x".to_string()]), ["c:x"]);
    }

    #[test]
    fn pills_classify_every_container_once() {
        let c = |state: &str, code: i64| json!({ "State": state, "ExitCode": code });
        let rows = [c("running", 0), c("exited", 0), c("exited", 137), c("exited", 143), c("exited", 1), c("created", 0), c("paused", 0), c("restarting", 1)];
        let count = |p: StateFilter| rows.iter().filter(|r| p.matches(r)).count();
        assert_eq!([StateFilter::All, StateFilter::Running, StateFilter::Stopped, StateFilter::Failed].map(count), [8, 1, 5, 2]);
        assert_eq!((StateFilter::of(&rows[4]), StateFilter::of(&rows[7])), (StateFilter::Failed, StateFilter::Failed));
    }

    #[test]
    fn rename_names_follow_the_engine_rule() {
        for ok in ["web", "a", "My_db-1.x", "9lives"] { assert_eq!(rename_problem("old", ok), None, "{ok}"); }
        assert_eq!(rename_problem("old", " web "), None);
        for bad in ["", "   ", "-web", ".web", "_web", "we b", "web/1", "wéb", "web:1"] { assert!(rename_problem("old", bad).is_some(), "{bad:?}"); }
        assert!(rename_problem("web", "web").is_some() && rename_problem("web", " web ").is_some());
    }

    #[test]
    fn exit_code_colour_rule() {
        let p = crate::theme::pal(true);
        let c = |state: &str, code: i64| json!({ "State": state, "ExitCode": code });
        for code in [0, 137, 143] { assert!(!failed(&c("exited", code)) && state_color(&c("exited", code), &p) == p.idle, "{code}"); }
        for code in [1, 2, 126, 255] { assert!(failed(&c("exited", code)) && state_color(&c("exited", code), &p) == p.danger, "{code}"); }
        assert_eq!((exit_code(&c("exited", 1)), exit_code(&c("running", 1))), (Some(1), None));
        assert!(!failed(&c("running", 1)));
        assert_eq!(exit_code(&json!({ "State": "exited" })), Some(0));
    }

    #[test]
    fn one_chip_in_the_colour_of_the_dot() {
        let p = crate::theme::pal(true);
        for (state, code, chip) in [("running", 0, None), ("exited", 0, None), ("exited", 3, Some(("Exit 3", p.danger))), ("restarting", 1, Some(("Restarting", p.warn))), ("paused", 0, Some(("Paused", p.warn)))] {
            let c = json!({ "State": state, "ExitCode": code });
            let got = trouble(&c, &p);
            assert_eq!(got.as_ref().map(|(x, col)| (x.as_str(), *col)), chip, "{state}");
            if let Some((_, col)) = got { assert_eq!(state_color(&c, &p), col, "{state}"); }
        }
    }

    #[test]
    fn port_chips_give_way_to_the_meters() {
        let at = |n: usize, meters: f32, room: f32| fit(&vec![60.0; n], |_| 30.0, meters, room); // 66 a chip, 36 for "+N"
        assert_eq!(at(3, 100.0, 298.0), (Some(3), true));
        assert_eq!(at(3, 100.0, 297.0), (Some(2), true));
        assert_eq!(at(5, 100.0, 900.0), (Some(3), true), "never more than three");
        assert_eq!(at(3, 100.0, 140.0), (Some(0), true), "only +3");
        assert_eq!(at(3, 100.0, 110.0), (None, true), "no chip before no meters");
        assert_eq!(at(3, 100.0, 80.0), (Some(0), false));
        assert_eq!(at(3, 0.0, 10.0), (None, false));
        assert_eq!(at(0, 100.0, 100.0), (Some(0), true));
    }

    #[test]
    fn a_busy_core_is_not_a_busy_machine() {
        assert_eq!((cpu_long(112.5, 24), cpu_long(1.6, 24), cpu_long(112.5, 0)), ("112.5% (1.1 of 24 cores)".into(), "1.6% (0.02 of 24 cores)".into(), "112.5%".into()));
        assert_eq!((meters_of(600.0, 24, 0, 0.0)[0].frac, meters_of(50.0, 0, 0, 0.0)[0].frac), (0.25, 0.5));
    }

    /// Nothing may ask for frames when nothing moves: an idle window must cost no CPU.
    #[test]
    fn a_settled_page_asks_for_no_frames() {
        let ctx = egui::Context::default();
        crate::fonts::install(&ctx);
        crate::theme::apply_theme(&ctx, egui::ThemePreference::Dark);
        let c = |id: &str, state: &str, group: &str| json!({ "Id": id, "Names": [id], "Image": "img", "State": state, "ExitCode": 1, "Labels": { "com.docker.compose.project": group } });
        let rows = [c("a", "running", "shop"), c("b", "exited", "shop"), c("c", "restarting", ""), c("d", "running", "")];
        let stats = Stats::from([("d".to_string(), Stat { id: "d".into(), cpu: 40.0, mem: 1 << 20, mem_limit: 1 << 30, ..Default::default() })]);
        let sys = json!({ "version": {}, "info": {}, "df": [{ "Type": "Images", "Active": 1, "Total": 2 }] });
        let hist = VecDeque::from([(1.0, 1), (2.0, 2)]);
        let mut now = 0.0;
        let mut settle = |busy: &[&str]| {
            let busy: HashSet<String> = busy.iter().map(|x| x.to_string()).collect();
            let mut wait = std::time::Duration::ZERO;
            for _ in 0..30 {
                now += 0.1;
                let screen = Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(900.0, 2000.0)));
                let mut out = ctx.run_ui(egui::RawInput { time: Some(now), screen_rect: screen, ..Default::default() }, |ui| {
                    containers(ui, &rows, "", StateFilter::All, &stats, &busy, &mut HashSet::new(), &mut None);
                    pulse(ui, &totals(stats.values()), Some(2), &hist, 130.0);
                    system(ui, Some(&sys), &stats, Some(2), &hist, &mut None);
                });
                out.textures_delta.clear();
                wait = out.viewport_output[&egui::ViewportId::ROOT].repaint_delay;
            }
            wait
        };
        assert_eq!(settle(&[]), std::time::Duration::MAX);
        assert_eq!(settle(&["d"]), std::time::Duration::from_millis(33), "a spinner turns, but not at the screen's refresh rate");
        assert_eq!(settle(&[]), std::time::Duration::MAX);
    }
}
