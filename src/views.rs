//! One list view per tab. Every row is a rounded card: status dot, title + subtitle, actions on the right.
use crate::podman::{ago, engine, first_name, human_size, open_url, port_items, ports, s, since, Stat};
use crate::i18n::{t, tf};
use crate::{Act, Ask, AMBER, GREEN, RED};
use eframe::egui::{self, collapsing_header::CollapsingState, Align, Color32, Layout, RichText};
use serde_json::Value;
use std::collections::{HashMap, HashSet, VecDeque};

pub type Stats = HashMap<String, Stat>;

fn stat_of<'a>(stats: &'a Stats, id: &str) -> Option<&'a Stat> { stats.get(short(id)) }

const IDLE: Color32 = Color32::from_rgb(112, 118, 138);
/// Room kept free on the right of a card for its action buttons.
const ACTIONS_W: f32 = 340.0;

fn card_frame(ui: &egui::Ui) -> egui::Frame {
    let dark = ui.visuals().dark_mode;
    egui::Frame::new()
        .fill(if dark { Color32::from_rgb(31, 34, 45) } else { Color32::WHITE })
        .stroke(egui::Stroke::new(1.0, if dark { Color32::from_rgb(48, 52, 68) } else { Color32::from_rgb(224, 227, 238) }))
        .corner_radius(10)
        .inner_margin(egui::Margin::symmetric(14, 10))
}

fn dot(ui: &mut egui::Ui, color: Color32) {
    let (r, _) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::hover());
    ui.painter().circle_filled(r.center(), 5.0, color);
}

type Metrics = Vec<(&'static str, String)>;

fn titles(ui: &mut egui::Ui, title: &str, sub: &str, links: &[(String, Option<u64>)], metrics: &Metrics) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        ui.set_max_width((ui.available_width() - ACTIONS_W).max(140.0));
        ui.add(egui::Label::new(RichText::new(title).strong().size(14.5)).truncate());
        if !sub.is_empty() {
            ui.add(egui::Label::new(RichText::new(sub).weak().size(12.0)).truncate());
        }
        if !links.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                ui.label(RichText::new(t("Ports")).weak().size(11.5));
                for (text, open) in links {
                    match open {
                        Some(p) => { if ui.link(RichText::new(text).size(12.0)).on_hover_text(tf!("Open http://localhost:{port}", port = p)).clicked() { open_url(&format!("http://localhost:{p}")); } }
                        None => { ui.label(RichText::new(text).size(12.0)); }
                    }
                }
            });
        }
        if !metrics.is_empty() {
            // Clip to the title column so a long line never runs under the buttons.
            let r = egui::Rect::from_min_size(ui.cursor().min, egui::vec2(ui.available_width(), 18.0));
            // Rough width per item; drop the last ones rather than cut a value in half.
            let mut keep = metrics.len();
            let est = |n: usize| metrics[..n].iter().map(|(k, v)| (k.len() + v.len()) as f32 * 6.3 + 18.0).sum::<f32>();
            while keep > 2 && est(keep) > r.width() { keep -= 1; }
            ui.scope_builder(egui::UiBuilder::new().max_rect(r), |ui| {
                ui.set_clip_rect(r.intersect(ui.clip_rect()));
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    for (i, (k, v)) in metrics[..keep].iter().enumerate() {
                        if i > 0 { ui.add_space(10.0); }
                        ui.label(RichText::new(*k).weak().size(11.5));
                        ui.label(RichText::new(v).size(12.0));
                    }
                });
            });
        }
    });
}

/// Actions are added right-to-left, so list them in reverse of how they should read.
fn row(ui: &mut egui::Ui, status: Option<Color32>, title: &str, sub: &str, actions: impl FnOnce(&mut egui::Ui)) {
    row_m(ui, |ui| if let Some(c) = status { dot(ui, c); }, title, sub, &[], &vec![], actions);
}

/// `lead` draws at the card's left edge: the status dot, and for containers a checkbox before it.
fn row_m(ui: &mut egui::Ui, lead: impl FnOnce(&mut egui::Ui), title: &str, sub: &str, links: &[(String, Option<u64>)], metrics: &Metrics, actions: impl FnOnce(&mut egui::Ui)) {
    card_frame(ui).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            lead(ui);
            titles(ui, title, sub, links, metrics);
            ui.with_layout(Layout::right_to_left(Align::Center), actions);
        });
    });
}

fn cpu_text(c: f64) -> String { format!("{c:.1}%") }

fn container_metrics(st: &Stat) -> Metrics {
    vec![
        (t("CPU"), cpu_text(st.cpu)),
        (t("Mem"), format!("{} ({:.1}%)", human_size(st.mem), st.mem_pct)),
        (t("PIDs"), st.pids.to_string()),
        (t("Net in/out"), format!("{} / {}", human_size(st.net.0), human_size(st.net.1))),
        (t("Disk r/w"), format!("{} / {}", human_size(st.block.0), human_size(st.block.1))),
    ]
}

fn sum_metrics(members: &[&Stat]) -> Metrics {
    let tot = totals(members.iter().copied());
    vec![
        (t("CPU"), cpu_text(tot.cpu)),
        (t("Mem"), human_size(tot.mem)),
        (t("PIDs"), tot.pids.to_string()),
        (t("Net in/out"), format!("{} / {}", human_size(tot.net.0), human_size(tot.net.1))),
    ]
}

/// Sum over running containers; used by group headers, the footer and the System page.
#[derive(Default)]
pub struct Totals { pub cpu: f64, pub mem: u64, pub mem_limit: u64, pub pids: u64, pub net: (u64, u64), pub block: (u64, u64), pub n: usize }

pub fn totals<'a>(it: impl Iterator<Item = &'a Stat>) -> Totals {
    it.fold(Totals::default(), |mut t, s| {
        t.cpu += s.cpu;
        t.mem += s.mem;
        t.mem_limit = t.mem_limit.max(s.mem_limit);
        t.pids += s.pids;
        t.net = (t.net.0 + s.net.0, t.net.1 + s.net.1);
        t.block = (t.block.0 + s.block.0, t.block.1 + s.block.1);
        t.n += 1;
        t
    })
}

#[derive(Clone, Copy, PartialEq)]
pub enum Tone { Neutral, Primary, Danger }

/// Outlined button; Primary is green, Danger red, both tinted on hover like the neutral one.
pub fn action(ui: &mut egui::Ui, text: &str, tip: &str, tone: Tone) -> bool {
    ui.scope(|ui| {
        let dark = ui.visuals().dark_mode;
        let color = match tone {
            Tone::Neutral => None,
            Tone::Primary => Some(if dark { GREEN } else { Color32::from_rgb(22, 140, 80) }),
            Tone::Danger => Some(if dark { Color32::from_rgb(255, 125, 125) } else { Color32::from_rgb(190, 30, 45) }),
        };
        if let Some(c) = color {
            let w = &mut ui.visuals_mut().widgets;
            for (s, fill, line) in [(&mut w.inactive, 0.10, 0.45), (&mut w.hovered, 0.24, 0.8), (&mut w.active, 0.36, 1.0)] {
                s.weak_bg_fill = c.gamma_multiply(fill);
                s.bg_stroke = egui::Stroke::new(1.0, c.gamma_multiply(line));
                s.fg_stroke = egui::Stroke::new(1.0, c);
            }
        }
        ui.add(egui::Button::new(RichText::new(text).size(12.5)).min_size(egui::vec2(0.0, 26.0))).on_hover_text(tip).clicked()
    })
    .inner
}

/// The ⋯ button: the actions a row uses less often, or that destroy something.
fn more(ui: &mut egui::Ui, items: impl FnOnce(&mut egui::Ui)) {
    ui.menu_button(MORE, items).response.on_hover_text(t("More actions"));
}

/// One entry of a ⋯ menu; closes the menu when picked. Danger entries are red.
fn item(ui: &mut egui::Ui, text: &str, danger: bool) -> bool {
    let label = RichText::new(text);
    let picked = ui.button(if danger { label.color(RED) } else { label }).clicked();
    if picked { ui.close(); }
    picked
}

/// Label of the row's "more actions" menu: egui's bundled font has no ⋯, so the plain ellipsis it does have.
const MORE: &str = "…";

fn btn(ui: &mut egui::Ui, text: &str, tip: &str) -> bool { action(ui, text, tip, Tone::Neutral) }

/// The sidebar's theme switch: a sun in dark mode, a crescent moon in light mode, drawn rather than typed
/// because egui's bundled fonts have neither symbol.
pub fn theme_button(ui: &mut egui::Ui, dark: bool, tip: &str) -> bool {
    let r = ui.add(egui::Button::new("").min_size(egui::vec2(28.0, 24.0))).on_hover_text(tip);
    let (c, col) = (r.rect.center(), ui.visuals().widgets.style(&r).fg_stroke.color);
    let at = |o: egui::Pos2, rad: f32, deg: f32| o + rad * egui::vec2(deg.to_radians().cos(), deg.to_radians().sin());
    let p = ui.painter();
    if dark {
        p.circle_filled(c, 3.5, col);
        for i in 0..8 { let a = i as f32 * 45.0; p.line_segment([at(c, 5.5, a), at(c, 7.5, a)], egui::Stroke::new(1.5, col)); }
    } else {
        // Outer circle r 7 minus a circle r 6 four px to the right; they cross at ±58.8° on the outer, ±93.6° on the inner.
        let (o, q) = (c - egui::vec2(1.5, 0.0), c + egui::vec2(2.5, 0.0));
        let mut pts: Vec<egui::Pos2> = (0..=24).map(|i| at(o, 7.0, 58.8 + i as f32 * 242.4 / 24.0)).collect();
        pts.extend((0..=24).map(|i| at(q, 6.0, 266.4 - i as f32 * 172.8 / 24.0)));
        p.add(egui::Shape::closed_line(pts, egui::Stroke::new(1.5, col)));
    }
    r.clicked()
}
fn danger(ui: &mut egui::Ui, text: &str, tip: &str) -> bool { action(ui, text, tip, Tone::Danger) }
fn primary(ui: &mut egui::Ui, text: &str, tip: &str) -> bool { action(ui, text, tip, Tone::Primary) }

/// A titled settings card.
pub fn section(ui: &mut egui::Ui, title: &str, body: impl FnOnce(&mut egui::Ui)) {
    ui.label(RichText::new(title.to_uppercase()).weak().small());
    card_frame(ui).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 10.0;
        body(ui);
    });
    ui.add_space(10.0);
}

fn note(ui: &mut egui::Ui, text: &str) {
    ui.add_space(60.0);
    ui.vertical_centered(|ui| ui.label(RichText::new(text).weak().size(15.0)));
}

/// A tab with no rows at all: say what is missing and, where the tab has a create action, offer it.
fn empty(ui: &mut egui::Ui, n: usize, msg: &str, create: Option<(&str, &str, Act)>, act: &mut Option<Act>) -> bool {
    if n > 0 { return false; }
    note(ui, msg);
    if let Some((label, tip, a)) = create {
        ui.add_space(10.0);
        ui.vertical_centered(|ui| { if primary(ui, label, tip) { *act = Some(a); } });
    }
    true
}

/// The filter hid every row of a list that does have rows.
fn no_match(ui: &mut egui::Ui, f: &str, n: usize) -> bool {
    let none = n == 0 && !f.is_empty();
    if none { note(ui, &tf!("Nothing matches “{filter}”", filter = f)); }
    none
}

fn short(id: &str) -> &str { &id[..12.min(id.len())] }

/// The pills above the container list. Running = State "running"; Failed = `failed`; Stopped = everything else.
#[derive(Clone, Copy, PartialEq, Default, Debug)]
pub enum StateFilter { #[default] All, Running, Stopped, Failed }

impl StateFilter {
    const ALL: [Self; 4] = [Self::All, Self::Running, Self::Stopped, Self::Failed];

    fn name(self) -> &'static str {
        match self { Self::All => t("All"), Self::Running => t("Running"), Self::Stopped => t("Stopped"), Self::Failed => t("Failed") }
    }

    /// The one pill (other than All) a container counts under.
    fn of(c: &Value) -> Self {
        if s(c, "State") == "running" { Self::Running } else if failed(c) { Self::Failed } else { Self::Stopped }
    }

    fn matches(self, c: &Value) -> bool { self == Self::All || self == Self::of(c) }
}

/// All / Running / Stopped / Failed, each with its count.
pub fn pills(ui: &mut egui::Ui, rows: &[Value], cur: &mut StateFilter) {
    ui.horizontal(|ui| {
        for p in StateFilter::ALL {
            let n = rows.iter().filter(|c| p.matches(c)).count();
            if ui.selectable_label(*cur == p, format!("{} {n}", p.name())).clicked() { *cur = p; }
        }
    });
}

/// Exit code of an exited container; None while it runs or was never started.
fn exit_code(c: &Value) -> Option<i64> {
    (s(c, "State") == "exited").then(|| c.get("ExitCode").and_then(Value::as_i64).unwrap_or(0))
}

/// Failed = exited with a code other than 0 or the stop/kill signals (137 = SIGKILL, 143 = SIGTERM).
fn failed(c: &Value) -> bool { exit_code(c).is_some_and(|x| ![0, 137, 143].contains(&x)) }

fn state_color(c: &Value) -> Color32 {
    if failed(c) { return RED; }
    match s(c, "State") {
        "running" => GREEN,
        "exited" | "stopped" | "created" => IDLE,
        _ => AMBER,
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

/// What the filter searches: name, image and published ports (so 5432 finds the database).
fn container_text(c: &Value) -> String { format!("{} {} {}", first_name(c), s(c, "Image"), ports(c)) }

/// What the bulk bar's buttons act on: the selected containers that are also visible under the text filter and state pill.
/// `start` holds the ones that are not running, `stop` the running ones.
#[derive(Debug, PartialEq, Default)]
pub struct Targets { pub all: Vec<String>, pub start: Vec<String>, pub stop: Vec<String> }

/// `f` is the lower-cased filter text, as `containers` gets it.
pub fn bulk_targets(rows: &[Value], f: &str, state: StateFilter, selected: &HashSet<String>) -> Targets {
    let mut t = Targets::default();
    for c in shown(rows, f, container_text).filter(|c| state.matches(c) && selected.contains(s(c, "Id"))) {
        let id = s(c, "Id").to_string();
        // Paused and restarting containers are left to their own row: `start` fails on a paused one and fails the whole batch.
        match s(c, "State") { "running" => t.stop.push(id.clone()), "exited" | "created" | "configured" | "stopped" => t.start.push(id.clone()), _ => {} }
        t.all.push(id);
    }
    t
}

/// Forgets selected containers that a fresh list no longer has.
pub fn prune_selection(selected: &mut HashSet<String>, rows: &Value) {
    let ids: HashSet<&str> = rows.as_array().into_iter().flatten().map(|c| s(c, "Id")).collect();
    selected.retain(|id| ids.contains(id.as_str()));
}

/// "3 selected   Start  Stop  Remove  Clear", above the list while anything is selected. Queuing an action ends the selection.
pub fn bulk_bar(ui: &mut egui::Ui, todo: &Targets, selected: &mut HashSet<String>, act: &mut Option<Act>) {
    let ids = |verb: &str, ids: &[String]| -> Vec<String> { [verb.to_string()].into_iter().chain(strings(ids)).collect() };
    ui.horizontal(|ui| {
        ui.label(RichText::new(tf!("{n} selected", n = todo.all.len())).strong());
        let go = |ui: &mut egui::Ui, on: bool, text: &str, tip: &str, tone: Tone| ui.add_enabled_ui(on, |ui| action(ui, text, tip, tone)).inner;
        if go(ui, !todo.start.is_empty(), t("Start"), t("Start the selected containers that are stopped"), Tone::Primary) {
            *act = Some(Act::Exec(ids("start", &todo.start), tf!("Started {n} containers", n = todo.start.len())));
            selected.clear();
        }
        if go(ui, !todo.stop.is_empty(), t("Stop"), t("Stop the selected containers that are running"), Tone::Neutral) {
            *act = Some(Act::Exec(ids("stop", &todo.stop), tf!("Stopped {n} containers", n = todo.stop.len())));
            selected.clear();
        }
        if go(ui, !todo.all.is_empty(), t("Remove"), t("Remove the selected containers"), Tone::Danger) {
            *act = Some(Act::Remove(hide_keys("c:", &todo.all), rm_args(&todo.all), tf!("Removed {n} containers", n = todo.all.len())));
            selected.clear();
        }
        if action(ui, t("Clear"), t("Unselect everything"), Tone::Neutral) { selected.clear(); }
    });
}

pub fn containers(ui: &mut egui::Ui, rows: &[Value], f: &str, state: StateFilter, stats: &Stats, selected: &mut HashSet<String>, act: &mut Option<Act>) {
    if empty(ui, rows.len(), t("No containers yet."), Some((t("+ Run image"), t("Run a container from an image"), Act::Run(String::new()))), act) { return; }
    let mut order: Vec<String> = vec![];
    let mut groups: HashMap<String, (String, Vec<&Value>)> = HashMap::new();
    let mut singles: Vec<&Value> = vec![];
    let hits: Vec<&Value> = shown(rows, f, container_text).filter(|c| state.matches(c)).collect();
    // A pill hides rows too, so the note names it.
    if hits.is_empty() && state != StateFilter::All {
        note(ui, &if f.is_empty() { tf!("No containers in “{state}”", state = state.name()) } else { tf!("No containers in “{state}” match “{filter}”", state = state.name(), filter = f) });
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
    for g in &order {
        let (label, members) = &groups[g];
        // A group of one is just a container; grouping starts at two.
        if members.len() < 2 { singles.extend(members); } else { group(ui, g, label, members, stats, selected, act); }
    }
    for c in singles { container_row(ui, c, stats, selected, act); }
}

fn group(ui: &mut egui::Ui, key: &str, name: &str, members: &[&Value], stats: &Stats, selected: &mut HashSet<String>, act: &mut Option<Act>) {
    let ids: Vec<String> = members.iter().map(|c| s(c, "Id").to_string()).collect();
    let running = members.iter().filter(|c| s(c, "State") == "running").count();
    let color = if running == members.len() { GREEN } else if running == 0 { IDLE } else { AMBER };
    let sub = tf!("{n} containers  ·  {running} running", n = members.len(), running = running);
    card_frame(ui).show(ui, |ui| {
        ui.set_width(ui.available_width());
        let id = egui::Id::unique(("group", key));
        CollapsingState::load_with_default_open(ui.ctx(), id, false)
            .show_header(ui, |ui| {
                dot(ui, color);
                titles(ui, name, &sub, &[], &sum_metrics(&members.iter().filter_map(|c| stat_of(stats, s(c, "Id"))).collect::<Vec<_>>()));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    more(ui, |ui| {
                        if item(ui, t("Remove all"), true) {
                            *act = Some(Act::Remove(hide_keys("c:", &ids), rm_args(&ids), tf!("Removed {n} containers", n = ids.len())));
                        }
                    });
                    if running > 0 && btn(ui, t("Stop all"), t("Stop the running containers")) {
                        *act = Some(Act::Exec(["stop"].map(String::from).into_iter().chain(strings(&ids)).collect(), tf!("Stopped {n} containers", n = running)));
                    }
                    if running < ids.len() && primary(ui, t("Start all"), t("Start the stopped containers")) {
                        *act = Some(Act::Exec(["start"].map(String::from).into_iter().chain(strings(&ids)).collect(), tf!("Started {n} containers", n = ids.len() - running)));
                    }
                });
            })
            .body(|ui| {
                ui.add_space(6.0);
                for c in members { container_row(ui, c, stats, selected, act); }
            });
    });
}

fn container_row(ui: &mut egui::Ui, c: &Value, stats: &Stats, selected: &mut HashSet<String>, act: &mut Option<Act>) {
    let (id, state, name) = (s(c, "Id").to_string(), s(c, "State"), first_name(c));
    let mut sub = s(c, "Image").to_string();
    let links = port_items(c);
    let started = c.get("StartedAt").and_then(Value::as_i64).unwrap_or(0);
    if let Some(code) = exit_code(c) { sub = tf!("Exited ({code})  ·  {sub}", code = code, sub = sub); }
    sub = if state == "running" && started > 0 {
        tf!("{sub}  ·  up {time}", sub = sub, time = since(started))
    } else {
        tf!("{sub}  ·  created {time}", sub = sub, time = ago(c.get("Created").and_then(Value::as_i64).unwrap_or(0)))
    };
    let metrics = if state == "running" { stat_of(stats, &id).map(container_metrics).unwrap_or_default() } else { vec![] };
    let tick = |ui: &mut egui::Ui| {
        let mut on = selected.contains(&id);
        if ui.checkbox(&mut on, "").changed() { if on { selected.insert(id.clone()); } else { selected.remove(&id); } }
        dot(ui, state_color(c));
    };
    row_m(ui, tick, &name, &sub, &links, &metrics, |ui| {
        more(ui, |ui| {
            if state == "running" && item(ui, t("Restart"), false) { *act = Some(Act::Exec(vec!["restart".into(), id.clone()], tf!("Restarted {name}", name = name))); }
            if item(ui, t("Info"), false) { *act = Some(Act::Inspect(name.clone(), vec!["inspect".into(), id.clone()])); }
            if item(ui, t("Rename"), false) { *act = Some(Act::Rename(id.clone(), name.clone())); }
            if item(ui, t("Remove"), true) { *act = Some(Act::Remove(hide_keys("c:", std::slice::from_ref(&id)), rm_args(std::slice::from_ref(&id)), tf!("Removed {name}", name = name))); }
        });
        if btn(ui, t("Logs"), t("Show logs")) { *act = Some(Act::Logs(id.clone())); }
        if state == "running" {
            if btn(ui, t("Shell"), t("Open a shell in this container")) { *act = Some(Act::Shell(id.clone())); }
            if btn(ui, t("Stop"), t("Stop")) { *act = Some(Act::Exec(vec!["stop".into(), id.clone()], tf!("Stopped {name}", name = name))); }
        } else if primary(ui, t("Start"), t("Start")) { *act = Some(Act::Exec(vec!["start".into(), id.clone()], tf!("Started {name}", name = name))); }
    });
}

// ---------- other tabs ----------

pub fn images(ui: &mut egui::Ui, rows: &[Value], f: &str, hidden: &HashSet<String>, act: &mut Option<Act>) {
    if empty(ui, rows.len(), t("No images yet."), Some((t("Pull image"), t("Download an image"), Act::Ask(Ask::Pull))), act) { return; }
    // podman lists an image once per tag; show one row per tag, each image once.
    let mut seen = std::collections::HashSet::new();
    let tags: Vec<(&Value, String)> = rows
        .iter()
        .filter(|i| seen.insert(s(i, "Id")))
        .flat_map(|i| {
            let n: Vec<String> = i.get("Names").and_then(Value::as_array).map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
            (if n.is_empty() { vec!["<none>".to_string()] } else { n }).into_iter().map(move |name| (i, name))
        })
        .filter(|(_, name)| f.is_empty() || name.to_lowercase().contains(f))
        // A pending remove names the tag, or the id of an untagged image (see `target` below).
        .filter(|(i, name)| !hidden.contains(&format!("i:{}", if name == "<none>" { s(i, "Id") } else { name.as_str() })))
        .collect();
    if no_match(ui, f, tags.len()) { return; }
    for (i, name) in tags {
        let id = s(i, "Id").to_string();
        let sub = format!("{}  ·  {}  ·  {}", short(&id), human_size(i.get("Size").and_then(Value::as_u64).unwrap_or(0)), ago(i.get("Created").and_then(Value::as_i64).unwrap_or(0)));
        // Remove by name when there is one: removing by id would delete every tag of the image.
        let target = if name == "<none>" { id.clone() } else { name.clone() };
        let what = if name == "<none>" { short(&id).to_string() } else { name.clone() };
        row(ui, None, &name, &sub, |ui| {
            if danger(ui, t("Remove"), t("Remove image")) { *act = Some(Act::Remove(hide_keys("i:", std::slice::from_ref(&target)), vec!["rmi".into(), target.clone()], tf!("Removed image {name}", name = what))); }
            if btn(ui, t("Info"), t("Inspect")) { *act = Some(Act::Inspect(name.clone(), vec!["image".into(), "inspect".into(), id.clone()])); }
            if primary(ui, t("Run"), t("Run a container from this image")) { *act = Some(Act::Run(target.clone())); }
        });
    }
}

pub fn volumes(ui: &mut egui::Ui, rows: &[Value], f: &str, act: &mut Option<Act>) {
    if empty(ui, rows.len(), t("No volumes yet."), Some((t("+ New volume"), t("Create a volume"), Act::Ask(Ask::Volume))), act) { return; }
    let hits: Vec<&Value> = shown(rows, f, |v| s(v, "Name").to_string()).collect();
    if no_match(ui, f, hits.len()) { return; }
    for v in hits {
        let name = s(v, "Name").to_string();
        let place = format!("{}  ·  {}", s(v, "Driver"), s(v, "Mountpoint"));
        // Sizes come from one `system df -v`; without them (it failed, or has no row for this volume) only the place is shown.
        let sub = match (v["UsedSize"].as_u64(), v["UsedBy"].as_u64()) {
            (Some(size), Some(n)) => tf!("{size}  ·  used by {n}  ·  {place}", size = human_size(size), n = n, place = place),
            _ => place,
        };
        row(ui, None, &name, &sub, |ui| {
            if danger(ui, t("Remove"), t("Remove volume")) { *act = Some(Act::Remove(hide_keys("v:", std::slice::from_ref(&name)), vec!["volume".into(), "rm".into(), name.clone()], tf!("Removed volume {name}", name = name))); }
        });
    }
}

/// Networks every engine creates itself and refuses to remove.
const BUILT_IN_NETWORKS: [&str; 5] = ["podman", "bridge", "host", "none", "nat"];

pub fn networks(ui: &mut egui::Ui, rows: &[Value], f: &str, act: &mut Option<Act>) {
    if empty(ui, rows.len(), t("No networks yet."), Some((t("+ New network"), t("Create a network"), Act::Ask(Ask::Network))), act) { return; }
    let hits: Vec<&Value> = shown(rows, f, |n| s(n, "name").to_string()).collect();
    if no_match(ui, f, hits.len()) { return; }
    for n in hits {
        let name = s(n, "name").to_string();
        let sub = format!("{}  ·  {}", s(n, "driver"), n.pointer("/subnets/0/subnet").and_then(Value::as_str).unwrap_or(t("no subnet")));
        row(ui, None, &name, &sub, |ui| {
            if !BUILT_IN_NETWORKS.contains(&name.as_str()) && danger(ui, t("Remove"), t("Remove network")) { *act = Some(Act::Remove(hide_keys("n:", std::slice::from_ref(&name)), vec!["network".into(), "rm".into(), name.clone()], tf!("Removed network {name}", name = name))); }
        });
    }
}

pub fn pods(ui: &mut egui::Ui, rows: &[Value], f: &str, act: &mut Option<Act>) {
    if empty(ui, rows.len(), &tf!("No pods yet. Create one with {cli} pod create.", cli = engine().cli()), None, act) { return; }
    let hits: Vec<&Value> = shown(rows, f, |p| s(p, "Name").to_string()).collect();
    if no_match(ui, f, hits.len()) { return; }
    for p in hits {
        let (id, st, name) = (s(p, "Id").to_string(), s(p, "Status"), s(p, "Name").to_string());
        let n = p.get("Containers").and_then(Value::as_array).map_or(0, Vec::len);
        row(ui, Some(if st == "Running" { GREEN } else if st == "Exited" { IDLE } else { AMBER }), &name, &tf!("{status}  ·  {n} containers", status = st, n = n), |ui| {
            if danger(ui, t("Remove"), t("Remove pod and its containers")) { *act = Some(Act::Confirm(tf!("Remove pod {name} and its containers?", name = name), vec!["pod".into(), "rm".into(), "-f".into(), id.clone()], tf!("Removed pod {name}", name = name), t("Remove").into())); }
            if st == "Running" {
                if btn(ui, t("Stop"), t("Stop")) { *act = Some(Act::Exec(vec!["pod".into(), "stop".into(), id.clone()], tf!("Stopped pod {name}", name = name))); }
            } else if primary(ui, t("Start"), t("Start")) { *act = Some(Act::Exec(vec!["pod".into(), "start".into(), id.clone()], tf!("Started pod {name}", name = name))); }
        });
    }
}

pub fn machines(ui: &mut egui::Ui, rows: &[Value], act: &mut Option<Act>) {
    if empty(ui, rows.len(), t("No machines yet."), Some((t("+ New machine"), t("Create a Podman virtual machine"), Act::NewMachine)), act) { return; }
    for m in rows {
        let name = s(m, "Name").trim_end_matches('*').to_string();
        let up = m.get("Running").and_then(Value::as_bool).unwrap_or(false);
        let bytes = |k| s(m, k).parse::<u64>().unwrap_or(0);
        let sub = tf!("{vm}  ·  {cpus} CPUs  ·  {mem} memory  ·  {disk} disk", vm = s(m, "VMType"), cpus = m.get("CPUs").and_then(Value::as_u64).unwrap_or(0), mem = human_size(bytes("Memory")), disk = human_size(bytes("DiskSize")));
        row(ui, Some(if up { GREEN } else { IDLE }), &name, &sub, |ui| {
            if danger(ui, t("Delete"), t("Delete the machine and everything inside it")) {
                *act = Some(Act::Confirm(tf!("Delete machine {name}? Every container, image and volume inside it is lost for good.", name = name), vec!["machine".into(), "rm".into(), "-f".into(), name.clone()], tf!("Deleted machine {name}", name = name), t("Delete").into()));
            }
            if up {
                if danger(ui, t("Stop"), t("Stop the machine (stops all its containers)")) { *act = Some(Act::Confirm(tf!("Stop machine {name}? Every container in it stops.", name = name), vec!["machine".into(), "stop".into(), name.clone()], tf!("Stopped machine {name}", name = name), t("Stop").into())); }
            } else if primary(ui, t("Start"), t("Start the machine")) { *act = Some(Act::Exec(vec!["machine".into(), "start".into(), name.clone()], tf!("Started machine {name}", name = name))); }
        });
    }
}

fn track_color(ui: &egui::Ui) -> Color32 {
    if ui.visuals().dark_mode { Color32::from_rgb(45, 49, 64) } else { Color32::from_rgb(226, 229, 240) }
}

fn bar(ui: &mut egui::Ui, frac: f64, color: Color32) {
    let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 8.0), egui::Sense::hover());
    ui.painter().rect_filled(r, 4.0, track_color(ui));
    let mut f = r;
    f.set_width((r.width() * frac.clamp(0.0, 1.0) as f32).max(if frac > 0.0 { 4.0 } else { 0.0 }));
    ui.painter().rect_filled(f, 4.0, color);
}

fn meter(ui: &mut egui::Ui, label: &str, value: &str, frac: f64) {
    ui.horizontal(|ui| {
        ui.label(label);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| ui.label(RichText::new(value).weak()));
    });
    bar(ui, frac, if frac > 0.9 { RED } else if frac > 0.7 { AMBER } else { GREEN });
}

fn spark(ui: &mut egui::Ui, title: &str, now: &str, vals: &[f64], max: f64, color: Color32) {
    ui.horizontal(|ui| {
        ui.label(title);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| ui.label(RichText::new(now).weak()));
    });
    let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 46.0), egui::Sense::hover());
    ui.painter().rect_filled(r, 6.0, track_color(ui));
    if vals.len() > 1 {
        let n = (vals.len() - 1) as f32;
        let pts: Vec<egui::Pos2> = vals.iter().enumerate().map(|(i, v)| {
            egui::pos2(r.left() + 4.0 + (r.width() - 8.0) * i as f32 / n, r.bottom() - 4.0 - (r.height() - 8.0) * (*v / max).clamp(0.0, 1.0) as f32)
        }).collect();
        ui.painter().add(egui::Shape::line(pts, egui::Stroke::new(1.8, color)));
    }
}

fn kv(ui: &mut egui::Ui, id: &str, rows: &[(&str, String)]) {
    egui::Grid::new(id).num_columns(2).spacing([24.0, 6.0]).show(ui, |ui| {
        for (k, v) in rows {
            ui.label(RichText::new(*k).weak());
            ui.label(v);
            ui.end_row();
        }
    });
}

pub fn system(ui: &mut egui::Ui, data: Option<&Value>, stats: &Stats, hist: &VecDeque<(f64, u64)>, act: &mut Option<Act>) {
    let Some(d) = data else { ui.label(t("Loading…")); return; };
    let host = &d["info"]["host"];
    let n = |k: &str| host[k].as_u64().unwrap_or(0);
    let (cores, mem_total, mem_avail, swap_total, swap_free) = (n("cpus").max(1), n("memTotal"), n("memAvailable"), n("swapTotal"), n("swapFree"));
    let text = |p: &str| d.pointer(p).and_then(Value::as_str).unwrap_or("-").to_string();

    // "podman version 6.2.1", "Docker version 29.1.0, build abc" -> the number part.
    let version = text("/version");
    let version = version.split_once(" version ").map_or(version.as_str(), |v| v.1).split(',').next().unwrap_or("").to_string();
    let uptime = host["uptime"].as_str().map(|u| u.split(" (").next().unwrap_or(u).to_string());
    section(ui, t("Engine"), |ui| {
        let mut rows = vec![
            (engine().label(), version),
            (t("Runtime"), format!("{} · cgroups {}", host["ociRuntime"]["name"].as_str().unwrap_or("-"), host["cgroupVersion"].as_str().unwrap_or("-"))),
            (t("System"), format!("{} {} · {} · {}", host["distribution"]["distribution"].as_str().unwrap_or(""), host["distribution"]["version"].as_str().unwrap_or(""), host["arch"].as_str().unwrap_or(""), host["kernel"].as_str().unwrap_or(""))),
            (t("Storage"), text("/info/store/graphRoot")),
        ];
        if let Some(u) = uptime { rows.insert(3, (t("Uptime"), u)); }
        kv(ui, "engine", &rows);
        if crate::podman::is_wsl() && danger(ui, t("Stop WSL distro"), t("Stop the distro the engine runs in, and its containers")) { *act = Some(Act::StopWsl); }
    });

    // Docker and nerdctl report totals only (no free memory, CPU load or uptime): plain numbers instead of meters.
    let live = host.get("memAvailable").is_some();
    section(ui, if live { t("Podman VM resources") } else { t("Engine resources") }, |ui| {
        if !live {
            kv(ui, "res", &[(t("CPU cores"), cores.to_string()), (t("Memory"), human_size(mem_total))]);
            return;
        }
        let busy = 100.0 - host["cpuUtilization"]["idlePercent"].as_f64().unwrap_or(100.0);
        let pct = format!("{busy:.1}");
        meter(ui, &tf!("CPU · {cores} cores", cores = cores), &tf!("{pct}% busy", pct = pct), busy / 100.0);
        let used = mem_total.saturating_sub(mem_avail);
        meter(ui, t("Memory"), &tf!("{used} of {total}", used = human_size(used), total = human_size(mem_total)), used as f64 / mem_total.max(1) as f64);
        if swap_total > 0 {
            let su = swap_total.saturating_sub(swap_free);
            meter(ui, t("Swap"), &tf!("{used} of {total}", used = human_size(su), total = human_size(swap_total)), su as f64 / swap_total as f64);
        }
    });

    let tot = totals(stats.values());
    section(ui, t("Containers right now"), |ui| {
        let cpu_pct = format!("{:.1}", tot.cpu);
        kv(ui, "totals", &[
            (t("Running"), tot.n.to_string()),
            (t("CPU"), tf!("{pct}% of {cores} cores", pct = cpu_pct, cores = cores)),
            (t("Memory"), tf!("{used} of {total}", used = human_size(tot.mem), total = human_size(tot.mem_limit.max(mem_total)))),
            (t("Processes"), tot.pids.to_string()),
            (t("Network in / out"), format!("{} / {}", human_size(tot.net.0), human_size(tot.net.1))),
            (t("Disk read / write"), format!("{} / {}", human_size(tot.block.0), human_size(tot.block.1))),
        ]);
        let cpu: Vec<f64> = hist.iter().map(|h| h.0).collect();
        let mem: Vec<f64> = hist.iter().map(|h| h.1 as f64).collect();
        let cmax = cpu.iter().cloned().fold(10.0, f64::max);
        let mmax = mem.iter().cloned().fold(64.0e6, f64::max);
        spark(ui, t("CPU history"), &format!("{:.1}%", tot.cpu), &cpu, cmax, GREEN);
        spark(ui, t("Memory history"), &human_size(tot.mem), &mem, mmax, Color32::from_rgb(120, 140, 255));
    });

    section(ui, t("Disk usage"), |ui| {
        egui::Grid::new("df").num_columns(4).spacing([28.0, 6.0]).show(ui, |ui| {
            for h in ["", t("In use / total"), t("Size"), t("Reclaimable")] { ui.label(RichText::new(h).weak().small()); }
            ui.end_row();
            for r in d["df"].as_array().map(Vec::as_slice).unwrap_or(&[]) {
                ui.label(s(r, "Type"));
                ui.label(format!("{} / {}", r["Active"], r["Total"]));
                ui.label(human_size(r["RawSize"].as_u64().unwrap_or(0)));
                ui.label(s(r, "Reclaimable"));
                ui.end_row();
            }
        });
    });

    ui.label(RichText::new(t("Clean up").to_uppercase()).weak().small());
    for (label, msg, args, done) in [
        (t("Remove stopped containers"), t("Remove all stopped containers?"), vec!["container", "prune", "-f"], t("Removed stopped containers")),
        (t("Remove unused images"), t("Remove all unused images?"), vec!["image", "prune", "-a", "-f"], t("Removed unused images")),
        (t("Remove unused volumes"), t("Remove all unused volumes? Their data is lost."), vec!["volume", "prune", "-f"], t("Removed unused volumes")),
    ] {
        row(ui, None, label, "", |ui| {
            if danger(ui, t("Clean up"), label) { *act = Some(Act::Confirm(msg.into(), args.iter().map(|a| a.to_string()).collect(), done.into(), t("Prune").into())); }
        });
    }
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
        assert!(MORE.chars().all(|c| have.contains_key(&c)));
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
        // Paused or restarting: removable, but neither started (start fails on paused) nor stopped from the bar.
        let odd = bulk_targets(&[c("6", "p", "paused"), c("7", "r", "restarting"), c("8", "n", "created")], "", StateFilter::All, &["6", "7", "8"].iter().map(|i| i.to_string()).collect());
        assert_eq!((odd.all.len(), odd.start, odd.stop), (3, vec!["8".to_string()], Vec::<String>::new()));
        let sel = |ids: &[&str]| ids.iter().map(|i| i.to_string()).collect::<HashSet<String>>();
        let ids = |v: &[&str]| v.iter().map(|i| i.to_string()).collect::<Vec<String>>();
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
        let rows = [c("running", 0), c("exited", 0), c("exited", 137), c("exited", 143), c("exited", 1), c("created", 0), c("paused", 0)];
        let count = |p: StateFilter| rows.iter().filter(|r| p.matches(r)).count();
        assert_eq!([StateFilter::All, StateFilter::Running, StateFilter::Stopped, StateFilter::Failed].map(count), [7, 1, 5, 1]);
        assert_eq!(StateFilter::of(&rows[4]), StateFilter::Failed);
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
        let c = |state: &str, code: i64| json!({ "State": state, "ExitCode": code });
        for code in [0, 137, 143] { assert!(!failed(&c("exited", code)) && state_color(&c("exited", code)) == IDLE, "{code}"); }
        for code in [1, 2, 126, 255] { assert!(failed(&c("exited", code)) && state_color(&c("exited", code)) == RED, "{code}"); }
        assert_eq!((exit_code(&c("exited", 1)), exit_code(&c("running", 1))), (Some(1), None));
        assert!(!failed(&c("running", 1)));
        assert_eq!(exit_code(&json!({ "State": "exited" })), Some(0));
    }
}

