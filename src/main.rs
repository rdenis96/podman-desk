#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod docker;
mod fonts;
mod i18n;
mod icons;
mod login;
mod podman;
mod selfupdate;
mod theme;
mod tray;
mod views;
mod widgets;

use eframe::egui::{self, Color32, RichText};
use fonts::{semi, strong};
use icons::Icon;
use podman::{engine, s, Engine, Stat};
use theme::{apply_theme, pal, Palette};
use widgets::*;
use views::*;
use crate::i18n::{t, tf};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::mpsc::{channel, Receiver, Sender},
    time::{Duration, Instant},
};


#[derive(PartialEq, Eq, Hash, Clone, Copy)]
enum Tab { Containers, Images, Volumes, Networks, Pods, Machines, System, Settings }

/// Saved on every change to %APPDATA%\Tender\settings.json (Windows) or ~/Library/Application Support/Tender/settings.json (macOS).
#[derive(Clone)]
struct Settings {
    check_updates: bool, theme: egui::ThemePreference, refresh: u64, zoom: f32,
    /// "auto", "podman", "docker" or "nerdctl".
    engine: String,
    /// Custom executable for the active engine; empty means find it.
    path: String,
    /// "auto" (the OS language), "en" or a code from `i18n::LANGS`.
    lang: String,
    /// Docker context or Podman connection every command is aimed at; empty means the engine's own default.
    connection: String,
    /// The engine `connection` was picked for (its CLI name).
    conn_engine: String,
    /// Start Tender at sign-in. The real state is read back when Settings opens; this is what was last set.
    launch_at_login: bool,
}

impl Default for Settings {
    fn default() -> Self { Self { check_updates: true, theme: egui::ThemePreference::System, refresh: 3, zoom: 1.0, engine: "auto".into(), path: String::new(), lang: "auto".into(), connection: String::new(), conn_engine: String::new(), launch_at_login: false } }
}

impl Settings {
    fn path() -> Option<std::path::PathBuf> {
        let base = if cfg!(windows) {
            std::env::var_os("APPDATA").map(std::path::PathBuf::from)
        } else if cfg!(target_os = "macos") {
            std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join("Library").join("Application Support"))
        } else {
            std::env::var_os("XDG_CONFIG_HOME").map(std::path::PathBuf::from).or_else(|| std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".config")))
        };
        base.map(|b| b.join("Tender").join("settings.json"))
    }

    /// The saved settings, and what to tell the user when their file could not be used.
    fn load() -> (Self, Option<String>) { Self::path().map_or_else(|| (Self::default(), None), |p| Self::load_from(&p)) }

    fn load_from(p: &std::path::Path) -> (Self, Option<String>) {
        let Ok(text) = std::fs::read(p) else { return (Self::default(), None) };
        match serde_json::from_slice(&text) {
            Ok(v) => (Self::from_json(&v), None),
            // The next save replaces the file, so what was in it is kept beside it.
            Err(_) => {
                let bad = p.with_extension("json.bad");
                (Self::default(), Some(match std::fs::write(&bad, text) {
                    Ok(()) => tf!("The settings file was damaged, so the defaults are used. A copy is in {path}", path = bad.display()),
                    Err(e) => tf!("The settings file was damaged, so the defaults are used. It could not be copied: {error}", error = e),
                }))
            }
        }
    }

    /// Every field falls back to its default when missing or of the wrong type.
    fn from_json(v: &Value) -> Self {
        let d = Self::default();
        Self {
            check_updates: v["check_updates"].as_bool().unwrap_or(d.check_updates),
            theme: match (v["theme"].as_str(), v["dark"].as_bool()) {
                (Some("system"), _) => egui::ThemePreference::System,
                (Some("dark"), _) => egui::ThemePreference::Dark,
                (Some("light"), _) => egui::ThemePreference::Light,
                // Files from before "theme" existed only have "dark".
                (_, Some(dark)) => if dark { egui::ThemePreference::Dark } else { egui::ThemePreference::Light },
                _ => d.theme,
            },
            refresh: v["refresh"].as_u64().unwrap_or(d.refresh),
            zoom: v["zoom"].as_f64().map_or(d.zoom, |z| (z as f32).clamp(0.7, 2.0)),
            engine: v["engine"].as_str().filter(|e| Engine::from_name(e).is_some()).unwrap_or("auto").to_string(),
            path: v["path"].as_str().unwrap_or("").to_string(),
            lang: v["lang"].as_str().filter(|l| *l == "en" || i18n::LANGS.iter().any(|x| x.0 == *l)).unwrap_or("auto").to_string(),
            connection: v["connection"].as_str().unwrap_or("").to_string(),
            conn_engine: v["conn_engine"].as_str().unwrap_or("").to_string(),
            launch_at_login: v["launch_at_login"].as_bool().unwrap_or(d.launch_at_login),
        }
    }

    fn save(&self) {
        if let Some(p) = Self::path() && let Err(e) = self.save_to(&p) { let _ = SAVE_ERROR.set(e.to_string()); }
    }

    /// Written beside the file and then renamed over it, so a crash cannot leave half of it.
    fn save_to(&self, p: &std::path::Path) -> std::io::Result<()> {
        if let Some(dir) = p.parent() { std::fs::create_dir_all(dir)?; }
        let tmp = p.with_extension("json.tmp");
        let mut f = std::fs::File::create(&tmp)?;
        std::io::Write::write_all(&mut f, serde_json::json!({ "theme": theme_name(self.theme), "refresh": self.refresh, "zoom": self.zoom, "engine": self.engine, "path": self.path, "check_updates": self.check_updates, "lang": self.lang, "connection": self.connection, "conn_engine": self.conn_engine, "launch_at_login": self.launch_at_login }).to_string().as_bytes())?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(&tmp, p)
    }
}

/// Why saving the settings failed the first time; `App::logic` tells the user once.
static SAVE_ERROR: std::sync::OnceLock<String> = std::sync::OnceLock::new();

fn theme_name(p: egui::ThemePreference) -> &'static str {
    match p { egui::ThemePreference::System => "system", egui::ThemePreference::Dark => "dark", egui::ThemePreference::Light => "light" }
}

/// How long a quit waits for each pending remove.
const FLUSH_SECS: u64 = 10;

/// Clicking on through the tabs within this time fetches only the first one and the one stayed on.
const SETTLE: Duration = Duration::from_millis(300);

/// How often the container list is read while no page shows it, for the tray's tooltip and the sidebar's count.
const IDLE_PS: Duration = Duration::from_secs(30);

const TABS: [Tab; 7] = [Tab::Containers, Tab::Images, Tab::Volumes, Tab::Networks, Tab::Pods, Tab::Machines, Tab::System];

fn tab_name(tab: Tab) -> &'static str {
    match tab {
        Tab::Containers => t("Containers"), Tab::Images => t("Images"), Tab::Volumes => t("Volumes"), Tab::Networks => t("Networks"),
        Tab::Pods => t("Pods"), Tab::Machines => t("Machines"), Tab::System => t("System"), Tab::Settings => t("Settings"),
    }
}

enum Msg {
    /// Generation (see `App::generation`), the fetch's number (see `App::seq`), tab, result.
    Data(u64, u64, Tab, Result<Value, String>),
    /// What is slow to read and follows a full fetch: the volumes with their sizes, or System's `df`. None: the list itself failed.
    Late(u64, Tab, Option<Result<Value, String>>),
    Stats(u64, Result<Vec<Stat>, String>),
    /// The engine that was checked, and its update check.
    Update(Engine, Result<podman::Update, String>),
    Upgrading(String),
    Upgraded(Result<String, String>),
    /// A newer Tender, and the result of installing it (on Ok, Tender quits so the new one can start).
    TenderUpdate(Result<podman::Update, String>),
    TenderInstalled(Result<(), String>),
    /// The result, and the number of its `Held` (0: it has none).
    Done(Result<String, String>, u64),
    /// The number of a `Pull`, and the latest line of its output.
    Pulling(u64, String),
    Pulled(u64, Result<String, String>),
    Text(String, Result<String, String>),
    /// Generation, Auto's pick, and the WSL command line when that is what reached an engine.
    Engine(u64, Engine, Option<String>),
    /// The engine they were listed for, and the list.
    Conns(Engine, Result<Vec<podman::Conn>, String>),
    WslStopped(Result<String, String>),
    /// What the CLI at the path typed in Settings answered to `--version`.
    Tested(u64, Result<String, String>),
}

/// What a row asked for; applied after drawing so the data stays immutably borrowed while drawing.
enum Act {
    /// Command, and the summary shown in the footer when it succeeds (empty: the raw command).
    Exec(Vec<String>, String),
    /// Question, command, the footer summary on success, and the verb on the confirm button ("Remove").
    Confirm(String, Vec<String>, String, String),
    /// A remove with Undo: what to hide from the lists (see `views::hide_keys`), the command, and the footer summary.
    /// Nothing runs for `UNDO_SECS`; then the command does.
    Remove(Vec<String>, Vec<String>, String),
    /// Container id and name.
    Logs(String, String),
    Inspect(String, Vec<String>),
    Shell(String),
    /// Container id and its current name: opens the rename window.
    Rename(String, String),
    Run(String),
    StopWsl,
    /// Open the one-field dialog of the Images / Volumes / Networks tab's create button.
    Ask(Ask),
    NewMachine,
}

/// How long a remove can be undone.
const UNDO_SECS: u64 = 6;

/// A remove waiting out its Undo window.
struct Pending { tab: Tab, keys: Vec<String>, args: Vec<String>, done: String, due: Instant }

/// The toast of a `Pending` (the one with the same `due`). It outlives it for `TOAST_OUT`, to fade out.
struct Toast { text: String, due: Instant, gone: Option<Instant> }

const TOAST_OUT: Duration = Duration::from_millis(150);
const TOAST_H: f32 = 49.0;
const TOAST_GAP: f32 = 8.0;

/// A command, from its start until the first list of its tab that was requested after it ended. That long its rows stay
/// hidden (`hide`, for a remove) or show a spinner (its `args`), so nothing flashes back in between.
struct Held { id: u64, tab: Tab, args: Vec<String>, hide: Vec<String>, /// The Run form that started it; it comes back when the command fails.
    form: Option<RunForm>, /// `App::seq` when the command ended: a list with a higher number was requested later.
    ended: Option<u64> }

/// List number `list` of `tab` has arrived.
fn release(held: &mut Vec<Held>, tab: Tab, list: u64) { held.retain(|h| h.tab != tab || h.ended.is_none_or(|end| list <= end)); }

/// `args` without the ids the same verb is already working on; empty when nothing is left, or when the very same command
/// still runs. So a second click does not send a second `stop`.
fn not_yet_running(held: &[Held], mut args: Vec<String>) -> Vec<String> {
    // Verbs followed by nothing but ids.
    if matches!(args.first().map(String::as_str), Some("start" | "stop" | "restart" | "pause" | "unpause")) {
        let ids = args.split_off(1);
        args.extend(ids.into_iter().filter(|id| !held.iter().any(|h| h.args[0] == args[0] && h.args[1..].contains(id))).collect::<Vec<_>>());
        if args.len() == 1 { args.clear(); }
    } else if held.iter().any(|h| h.ended.is_none() && h.args == args) { args.clear(); }
    args
}

/// A running `pull`: the engine it runs on (see `App::generation`), the latest line of its output, and the flag that cancels it.
struct Pull { id: u64, generation: u64, image: String, line: String, stop: std::sync::Arc<std::sync::atomic::AtomicBool> }

#[derive(Clone, Copy, PartialEq)]
enum Ask { Pull, Volume, Network }

struct RenameForm { id: String, old: String, text: String, /// Focus the field once, when the window opens.
    focus: bool, /// Rename was pressed once: from then on the problem, if any, is shown.
    tried: bool }

struct Viewer { title: String, /// As the engine printed it; every line of a log starts with its timestamp.
    text: String, logs_of: Option<String>, follow: bool, find: String, last: Instant, loading: bool, /// Why the last load failed; what was read before stays on screen.
    error: String, stamps: bool, /// How many lines of the log are wanted, how many the last request asked for, and how many came.
    tail: usize, asked: usize, lines: usize, /// The scroll position belongs to one opening of the window.
    opened: Instant, /// Scrolled to the end. Follow waits while it is not, or old lines dropping out at the top would move the text being read.
    bottom: bool, copied: Option<Instant>, /// The text on screen and the number of lines the search found (see `update`).
    shown: std::sync::Arc<egui::text::LayoutJob>, hits: usize }

impl Viewer {
    fn new(title: String, text: String, logs_of: Option<String>) -> Self {
        let tail = podman::LOG_TAILS[0];
        let mut v = Self { title, text, logs_of, follow: false, find: String::new(), last: Instant::now(), loading: false, error: String::new(), stamps: false, tail, asked: tail, lines: 0, opened: Instant::now(), bottom: true, copied: None, shown: Default::default(), hits: 0 };
        v.update();
        v
    }

    /// Rebuilds what is shown. Only when the text, the search or Timestamps changes, never per frame: it can be 5000 lines.
    fn update(&mut self) {
        let all = if self.logs_of.is_some() { podman::log_view(&self.text, self.stamps) } else { self.text.clone() };
        let plain = egui::TextFormat::simple(egui::FontId::monospace(12.5), Color32::PLACEHOLDER);
        let mark = egui::TextFormat { background: Palette::tint(pal(true).warn, 0.35), ..plain.clone() };
        let needle = self.find.to_lowercase();
        self.lines = self.text.lines().count();
        self.hits = 0;
        let mut job = egui::text::LayoutJob::default();
        if needle.is_empty() { job.append(&all, 0.0, plain); } else {
            for l in all.lines() {
                let low = l.to_lowercase();
                if !low.contains(&needle) { continue; }
                if self.hits > 0 { job.append("\n", 0.0, plain.clone()); }
                self.hits += 1;
                let mut at = 0;
                // A few letters change length in lowercase, which moves everything after them: such a line gets no marks.
                for (i, m) in low.match_indices(&needle).filter(|_| low.len() == l.len()) {
                    let (Some(before), Some(hit)) = (l.get(at..i), l.get(i..i + m.len())) else { continue };
                    if !before.is_empty() { job.append(before, 0.0, plain.clone()); }
                    job.append(hit, 0.0, mark.clone());
                    at = i + m.len();
                }
                job.append(&l[at..], 0.0, plain.clone());
            }
        }
        self.shown = job.into();
    }
}

#[derive(Default, Clone)]
struct RunForm { image: String, name: String, ports: String, /// One entry per line: a comma is legal inside both.
    env: String, volume: String, network: String, /// Index into `restart_policies`.
    restart: usize, command: String, /// "More options" is open.
    more: bool, /// Why the last try failed; shown in the form.
    error: String }

struct App {
    tab: Tab,
    data: HashMap<Tab, Value>,
    filter: String,
    /// Not saved: the Containers pills start at All on every launch.
    state_filter: StateFilter,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    last_fetch: Instant,
    force: bool,
    fetching: bool,
    stats_fetching: bool,
    last_stats: Instant,
    update: Option<podman::Update>,
    tender_update: Option<podman::Update>,
    /// Downloading a new Tender: its banner shows a spinner instead of buttons.
    installing: bool,
    stats: Stats,
    hist: VecDeque<(f64, u64)>,
    busy: usize,
    status: Option<(bool, String, Instant)>,
    offline: Option<String>,
    viewer: Option<Viewer>,
    check: Check,
    /// The path that Settings > Test is trying, and the answer for the path in the field.
    testing: Option<(u64, String)>,
    tested: Option<Result<String, String>>,
    confirm: Option<(String, Vec<String>, String, String)>,
    rename: Option<RenameForm>,
    run: Option<RunForm>,
    machine: Option<(podman::NewMachine, String)>,
    ask: Option<(Ask, String)>,
    cfg: Settings,
    path_edit: String,
    /// Auto detection is running; nothing is fetched until it answers.
    detecting: bool,
    update_checked: bool,
    /// The user stopped the engine's WSL distro: nothing is fetched (that would boot it again) until they start it.
    wsl_stopped: Option<String>,
    /// While Update runs: the latest line of its output, shown in the banner.
    upgrading: Option<String>,
    /// Ids of the ticked containers. Only the visible ones are acted on; a refresh drops ids that no longer exist.
    selected: HashSet<String>,
    /// Bumped on every engine or connection switch, so lists and stats fetched before it are dropped.
    generation: u64,
    /// The engine's contexts / connections for the Settings row; None while loading.
    conns: Option<Result<Vec<podman::Conn>, String>>,
    /// Removes in their Undo window. Their items are hidden from the lists; nothing has run yet.
    pending: Vec<Pending>,
    /// None when the platform has no tray: closing the window then quits.
    tray: Option<tray::Tray>,
    tray_rx: Receiver<tray::Cmd>,
    tray_tip: String,
    /// Whether Tender starts at login, read from the system each time Settings opens.
    login_on: bool,
    /// Quit was chosen in the tray menu: the close that follows must not hide the window again.
    quitting: bool,
    /// Numbers fetches, commands and pulls in the order they start, so a late answer can be told from a new one.
    seq: u64,
    /// The newest fetch for the open tab: only its answer ends `fetching` and decides `offline`.
    fetch_id: u64,
    /// The number of the list in `data`: an older one that arrives later is dropped.
    newest: HashMap<Tab, u64>,
    /// No list is fetched before this (see `SETTLE`).
    fetch_at: Instant,
    /// When the container list was last asked for; None: it is due (see `IDLE_PS`).
    last_ps: Option<Instant>,
    /// A `system df` is running (they are slow, so one at a time), and whether another one was asked for meanwhile.
    df: Option<bool>,
    held: Vec<Held>,
    pulls: Vec<Pull>,
    toasts: Vec<Toast>,
    /// The footer's message is neither good nor bad news.
    neutral: bool,
    /// The close button hid the window to the tray (see `App::away`).
    hidden_to_tray: bool,
    /// From the click on Stop until the WSL distro is down: like `wsl_stopped`, nothing may start it again.
    stopping_wsl: bool,
    save_error_told: bool,
    /// The interface size egui had last frame: its own Ctrl +, - and 0 change it too.
    zoom_seen: f32,
    /// The sidebar's height last frame.
    nav_h: f32,
}

fn new_machine_form() -> (podman::NewMachine, String) {
    (podman::NewMachine { name: String::new(), cpus: 2, mem_mb: 2048, disk_gb: 50, rootful: false, start: false }, String::new())
}

/// Ids of the containers in a Containers list whose state passes `on`.
fn ids_where(list: Option<&Value>, on: impl Fn(&str) -> bool) -> Vec<String> {
    list.and_then(Value::as_array).into_iter().flatten().filter(|c| on(s(c, "State"))).map(|c| s(c, "Id").to_string()).collect()
}

/// Tender's own words for an answer that came too late or made no sense (see `podman::query` and `podman::json`). The engine
/// may well be up then, so the last good list stays on screen.
fn no_answer(e: &str) -> bool {
    let cli = engine().cli();
    let bare: String = e.chars().filter(|c| !c.is_ascii_digit()).collect(); // how long it waited does not matter
    bare == tf!("{cli} did not answer within {secs} s", cli = cli, secs = "") || e.starts_with(&tf!("bad JSON from {cli}: {error}", cli = cli, error = ""))
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>, instance: Option<std::net::TcpListener>) -> Self {
        let (cfg, damaged) = Settings::load();
        i18n::set(&cfg.lang);
        fonts::install(&cc.egui_ctx);
        apply_theme(&cc.egui_ctx, cfg.theme);
        #[cfg(windows)]
        theme::set_title_bar(cc, cfg.theme);
        cc.egui_ctx.set_zoom_factor(cfg.zoom);
        let (tx, rx) = channel();
        let (tray_tx, tray_rx) = channel();
        // A second launch connects here: answer it so it knows it is us, then show the window.
        if let Some(l) = instance {
            let (tx, ctx) = (tray_tx.clone(), cc.egui_ctx.clone());
            std::thread::spawn(move || for s in l.incoming().flatten() {
                let _ = std::io::Write::write_all(&mut &s, INSTANCE_HELLO);
                let _ = tx.send(tray::Cmd::Open);
                ctx.request_repaint();
            });
        }
        let tray = tray::Tray::new(&cc.egui_ctx, tray_tx);
        let mut app = Self {
            update: None, tender_update: None, installing: false,
            tab: Tab::Containers, data: HashMap::new(), filter: String::new(), state_filter: StateFilter::default(), tx, rx,
            last_fetch: Instant::now(), force: true, fetching: false, stats_fetching: false, last_stats: Instant::now(), stats: Stats::new(), hist: VecDeque::new(), busy: 0, status: None,
            offline: None, viewer: None, check: Check::default(), testing: None, tested: None, confirm: None, rename: None, run: None, machine: None, ask: None,
            path_edit: cfg.path.clone(), cfg, detecting: false, update_checked: false, wsl_stopped: None, upgrading: None, conns: None, selected: HashSet::new(), generation: 0, pending: vec![], tray, tray_rx, tray_tip: String::new(), login_on: false, quitting: false,
            seq: 0, fetch_id: 0, newest: HashMap::new(), fetch_at: Instant::now(), last_ps: None, df: None, held: vec![], pulls: vec![], toasts: vec![], neutral: false,
            hidden_to_tray: false, stopping_wsl: false, save_error_told: false, zoom_seen: 0.0, nav_h: 0.0,
        };
        app.zoom_seen = app.cfg.zoom;
        app.pick_engine(&cc.egui_ctx);
        if let Some(e) = damaged { app.say(Err(e)); }
        // Tender's own check does not wait for an engine: it matters most when none is found.
        if app.cfg.check_updates {
            let (tx, ctx) = (app.tx.clone(), cc.egui_ctx.clone());
            std::thread::spawn(move || {
                let _ = tx.send(Msg::TenderUpdate(selfupdate::check()));
                ctx.request_repaint();
            });
        }
        app
    }

    /// Applies the engine and path settings: an explicit engine at once, Auto in the background.
    /// Clears everything the old engine showed; fetches still in flight from it are dropped on arrival (`generation`).
    fn pick_engine(&mut self, ctx: &egui::Context) {
        // Pending removes were aimed at the old host: send them off now, before the binary and connection change under them.
        for p in std::mem::take(&mut self.pending) { self.launch(ctx, p.tab, p.args, p.done, vec![], None); }
        self.held.clear();
        // These name objects of the old engine.
        (self.viewer, self.confirm, self.rename) = (None, None, None);
        self.generation += 1;
        podman::set_binary(&self.cfg.path);
        podman::set_connection(&self.cfg.conn_engine, &self.cfg.connection);
        self.conns = None;
        self.selected.clear();
        self.data.clear();
        self.stats.clear();
        self.hist.clear();
        (self.offline, self.status, self.update, self.update_checked) = (None, None, None, false);
        (self.force, self.fetching, self.stats_fetching, self.df, self.last_ps) = (true, false, false, None, None);
        self.wsl_stopped = None;
        match Engine::from_name(&self.cfg.engine) {
            Some(e) => { podman::set_engine(e); podman::keep_wsl_alive(); self.detecting = false; self.check_update(ctx); self.fetch_conns(ctx); }
            None => {
                self.detecting = true;
                let (tx, ctx, generation) = (self.tx.clone(), ctx.clone(), self.generation);
                std::thread::spawn(move || {
                    let (e, bin) = podman::detect_engine();
                    let _ = tx.send(Msg::Engine(generation, e, bin));
                    ctx.request_repaint();
                });
            }
        }
    }

    /// Refresh, when the user asks for it. With no engine in reach, Auto looks again: the one started since may be another one.
    fn refresh(&mut self, ctx: &egui::Context) {
        self.force = true;
        // `pick_engine` sends pending removes off and forgets the form of a `run` that has not ended: not for a mere refresh.
        let idle = self.pending.is_empty() && self.held.iter().all(|h| h.form.is_none());
        if idle && self.cfg.engine == "auto" && self.cfg.path.is_empty() && self.offline.as_ref().is_some_and(|e| !no_answer(e)) {
            // Most likely it is the same engine again, so its messages and update check stay (see `Msg::Engine`).
            let kept = (self.status.take(), self.update.take(), self.update_checked);
            self.pick_engine(ctx);
            (self.status, self.update, self.update_checked) = kept;
        }
    }

    /// Nothing may be fetched: the engine is not known yet, or its WSL distro is stopped (a command would boot it again).
    fn asleep(&self) -> bool { self.detecting || self.stopping_wsl || self.wsl_stopped.is_some() }

    /// The window is hidden in the tray. Focus tells when something else than Tender showed it again.
    fn away(&self, ctx: &egui::Context) -> bool { self.hidden_to_tray && !ctx.input(|i| i.viewport().focused.unwrap_or(true)) }

    /// The next number of `seq`.
    fn next(&mut self) -> u64 { self.seq += 1; self.seq }

    /// Shows a result in the footer. A success does not push away an error the user has hardly had time to read.
    fn say(&mut self, r: Result<String, String>) {
        if r.is_ok() && self.status.as_ref().is_some_and(|(ok, _, at)| !ok && at.elapsed() < Duration::from_secs(10)) { return; }
        self.neutral = false;
        self.status = Some((r.is_ok(), r.unwrap_or_else(|e| e), Instant::now()));
    }

    /// Makes the saved setting match what the system really has.
    fn read_login(&mut self) {
        self.login_on = login::is_enabled();
        if self.cfg.launch_at_login != self.login_on { self.cfg.launch_at_login = self.login_on; self.cfg.save(); }
    }

    /// Lists the engine's contexts / connections for Settings; only while that page is open, and never for nerdctl.
    fn fetch_conns(&mut self, ctx: &egui::Context) {
        if self.tab != Tab::Settings || self.detecting || engine() == Engine::Nerdctl { return; }
        // The CLI is inside the distro: asking it would boot that.
        if self.stopping_wsl || self.wsl_stopped.is_some() { self.conns = Some(Err(t("the WSL distro is stopped").into())); return; }
        self.conns = None;
        let (tx, ctx, e) = (self.tx.clone(), ctx.clone(), engine());
        std::thread::spawn(move || {
            let _ = tx.send(Msg::Conns(e, podman::connections()));
            ctx.request_repaint();
        });
    }

    /// Once per launch, after the engine is known, off the UI thread; failures (offline, rate limit) are silent.
    fn check_update(&mut self, ctx: &egui::Context) {
        if !self.cfg.check_updates || self.update_checked { return; }
        self.update_checked = true;
        let (tx, ctx, e) = (self.tx.clone(), ctx.clone(), engine());
        std::thread::spawn(move || {
            let _ = tx.send(Msg::Update(e, podman::check_update()));
            ctx.request_repaint();
        });
    }

    /// Reads the list of `tab`. `full`: the tab was just opened or Refresh was pressed, so what takes long to read (volume sizes,
    /// `system df`) is read again and follows on its own (`Msg::Late`); a timed poll keeps what there was.
    fn fetch(&mut self, ctx: &egui::Context, tab: Tab, full: bool) {
        let id = self.next();
        if tab == self.tab { (self.fetch_id, self.fetching, self.last_fetch) = (id, true, Instant::now()); }
        if tab == Tab::Containers { self.last_ps = Some(Instant::now()); }
        let slow = full && matches!(tab, Tab::Volumes | Tab::System) && match &mut self.df { Some(again) => { *again = true; false } df => { *df = Some(false); true } };
        let (tx, ctx, generation) = (self.tx.clone(), ctx.clone(), self.generation);
        std::thread::spawn(move || {
            let r = match tab {
                Tab::Containers => podman::json(&["ps", "-a", "--format", "json"]),
                Tab::Images => podman::json(&["images", "--format", "json"]),
                Tab::Volumes => podman::json(&["volume", "ls", "--format", "json"]),
                Tab::Networks => podman::json(&["network", "ls", "--format", "json"]),
                Tab::Pods => podman::json(&["pod", "ps", "--format", "json"]),
                Tab::Machines => podman::json(&["machine", "list", "--format", "json"]),
                Tab::System => podman::query(&["--version"]).and_then(|v| Ok(serde_json::json!({ "version": v, "info": podman::json(&["info", "--format", "json"])? }))),
                Tab::Settings => Ok(Value::Null),
            };
            let list = r.as_ref().ok().filter(|_| slow).cloned();
            let _ = tx.send(Msg::Data(generation, id, tab, r));
            ctx.request_repaint();
            if !slow { return; }
            let late = list.map(|v| if tab == Tab::Volumes { Ok(podman::volumes_with_usage(v, None)) } else { podman::json(&["system", "df", "--format", "json"]) });
            let _ = tx.send(Msg::Late(generation, tab, late));
            ctx.request_repaint();
        });
    }

    fn fetch_stats(&mut self, ctx: &egui::Context) {
        self.stats_fetching = true;
        self.last_stats = Instant::now();
        let (tx, ctx, generation) = (self.tx.clone(), ctx.clone(), self.generation);
        std::thread::spawn(move || {
            let r = podman::json(&["stats", "--no-stream", "--format", "json"]).map(|v| {
                let cores = podman::cores();
                podman::parse_stats(&v).into_iter().map(|s| Stat { cores, ..s }).collect()
            });
            let _ = tx.send(Msg::Stats(generation, r));
            ctx.request_repaint();
        });
    }

    /// Keys of everything a remove has hidden, for the lists.
    fn hidden(&self) -> HashSet<String> {
        self.pending.iter().flat_map(|p| &p.keys).chain(self.held.iter().flat_map(|h| &h.hide)).cloned().collect()
    }

    /// Ids (or names, for machines) of everything a command is running on: their rows show a spinner. Other words of a command do no harm.
    fn working(&self) -> HashSet<String> { self.held.iter().flat_map(|h| h.args.iter().skip(1)).cloned().collect() }

    /// Runs a CLI command in the background, reports the result, then refreshes.
    fn exec(&mut self, ctx: &egui::Context, args: Vec<String>, done: String) {
        let args = not_yet_running(&self.held, args);
        let args = if args.first().is_some_and(|a| a == "stop") { podman::with_infra(self.data.get(&Tab::Containers), args) } else { args };
        if !args.is_empty() { self.launch(ctx, self.tab, args, done, vec![], None); }
    }

    /// `exec` without a look at what runs already. `tab` is the one that lists what the command is about.
    fn launch(&mut self, ctx: &egui::Context, tab: Tab, args: Vec<String>, done: String, hide: Vec<String>, form: Option<RunForm>) -> std::thread::JoinHandle<()> {
        let cmd = podman::command(&args); // built here: a switch right after must not send it to another host
        let done = if done.is_empty() { tf!("{cli} {args}  (done)", cli = engine().cli(), args = args.join(" ")) } else { done };
        let (id, verb) = (self.next(), args.first().cloned());
        self.busy += 1;
        // Settings has no list that would release it.
        if tab != Tab::Settings { self.held.push(Held { id, tab, args, hide, form, ended: None }); }
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let r = podman::run_cmd(cmd, verb.as_deref()).map(|out| match podman::reclaimed(&out) { Some(size) => tf!("{done}, freed {size}", done = done, size = size), None => done });
            let _ = tx.send(Msg::Done(r, id));
            ctx.request_repaint();
        })
    }

    /// Starts the container the Run form describes. When the command fails, the form comes back with what was typed and the error.
    fn run_container(&mut self, ctx: &egui::Context, form: RunForm, args: Vec<String>, done: String) { self.launch(ctx, self.tab, args, done, vec![], Some(form)); }

    /// Pulls an image, with its progress and a Cancel button in a banner.
    fn pull(&mut self, ctx: &egui::Context, image: String) {
        if self.pulls.iter().any(|p| p.image == image && p.generation == self.generation) { return; }
        let (id, stop) = (self.next(), std::sync::Arc::default());
        self.busy += 1;
        self.pulls.push(Pull { id, generation: self.generation, image: image.clone(), line: String::new(), stop: std::sync::Arc::clone(&stop) });
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let r = podman::pull(&image, &stop, |l| { let _ = tx.send(Msg::Pulling(id, l)); ctx.request_repaint(); });
            let _ = tx.send(Msg::Pulled(id, r));
            ctx.request_repaint();
        });
    }

    fn stop_wsl(&mut self, ctx: &egui::Context) {
        self.busy += 1;
        self.stopping_wsl = true;
        self.viewer = None; // Follow would boot the distro again
        // So would removes still in their Undo window: they run first.
        let first: Vec<_> = std::mem::take(&mut self.pending).into_iter().map(|p| self.launch(ctx, p.tab, p.args, p.done, p.keys, None)).collect();
        let (tx, ctx, cli) = (self.tx.clone(), ctx.clone(), podman::bin());
        std::thread::spawn(move || {
            // Not for ever: stopping the distro is also the way out of an engine that hangs.
            let until = Instant::now() + Duration::from_secs(FLUSH_SECS);
            while first.iter().any(|job| !job.is_finished()) && Instant::now() < until { std::thread::sleep(Duration::from_millis(50)); }
            let _ = tx.send(Msg::WslStopped(podman::stop_wsl(&cli)));
            ctx.request_repaint();
        });
    }

    fn view(&mut self, ctx: &egui::Context, title: String, logs_of: Option<String>, args: Vec<String>) {
        // Reloading the same window keeps its text, follow and search so refreshes do not flicker.
        let v = match self.viewer.take().filter(|v| v.title == title) {
            Some(v) => Viewer { logs_of, last: Instant::now(), loading: true, asked: v.tail, ..v },
            None => Viewer { loading: true, ..Viewer::new(title.clone(), String::new(), logs_of) },
        };
        let tail = v.asked;
        self.viewer = Some(v);
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let a: Vec<&str> = args.iter().map(String::as_str).collect();
            let is_logs = a[0] == "logs";
            let r = if is_logs { podman::logs(a[1], tail) } else { podman::query(&a) };
            let r = r.map(|t| match serde_json::from_str::<Value>(&t) {
                Ok(v) if !is_logs => serde_json::to_string_pretty(&v).unwrap_or(t),
                _ => t,
            });
            let _ = tx.send(Msg::Text(title, r));
            ctx.request_repaint();
        });
    }

    fn drain(&mut self, ctx: &egui::Context) {
        while let Ok(m) = self.rx.try_recv() {
            match m {
                Msg::Data(generation, id, tab, r) => {
                    if generation != self.generation { continue; } // from before an engine or connection switch
                    // An answer for a tab the user has left is stored, but says nothing about the page that is open.
                    let here = tab == self.tab && id == self.fetch_id;
                    if here { self.fetching = false; }
                    match r {
                        Ok(mut v) if self.newest.get(&tab).is_none_or(|n| *n < id) => {
                            if here { self.offline = None; }
                            if tab == Tab::Containers { prune_selection(&mut self.selected, &v); }
                            // What `Msg::Late` brought last time stays until it brings it again.
                            let old = self.data.get(&tab).unwrap_or(&Value::Null);
                            match tab {
                                Tab::Volumes => v = podman::volumes_with_usage(v, Some(old)),
                                Tab::System => for k in ["df", "df_error"] { if let Some(x) = old.get(k) { v[k] = x.clone(); } },
                                _ => {}
                            }
                            self.data.insert(tab, v);
                            self.newest.insert(tab, id);
                            release(&mut self.held, tab, id);
                        }
                        Ok(_) => {} // a newer list is already there
                        Err(e) => if here { self.offline = Some(e); },
                    }
                }
                Msg::Late(generation, tab, r) => {
                    if generation != self.generation { continue; }
                    if self.df.take() == Some(true) { self.force = true; }
                    let (Some(r), Some(v)) = (r, self.data.get_mut(&tab)) else { continue };
                    if let Some(o) = v.as_object_mut() {
                        o.retain(|k, _| k != "df" && k != "df_error");
                        match r { Ok(df) => o.insert("df".into(), df), Err(e) => o.insert("df_error".into(), e.into()) };
                    } else if let Ok(sized) = r { *v = podman::volumes_with_usage(v.take(), Some(&sized)); } // onto the newest list
                }
                Msg::Stats(generation, r) => {
                    if generation != self.generation { continue; }
                    self.stats_fetching = false;
                    // Podman errors when nothing runs, which just means no numbers. After any other failure the last ones stay.
                    let idle = self.data.get(&Tab::Containers).is_some_and(|l| ids_where(Some(l), |s| s == "running").is_empty());
                    let Some(v) = r.ok().or(idle.then(Vec::new)) else { continue };
                    self.stats = v.into_iter().map(|s| (s.id.clone(), s)).collect();
                    let t = totals(self.stats.values());
                    self.hist.push_back((t.cpu, t.mem));
                    if self.hist.len() > 120 { self.hist.pop_front(); }
                }
                // After a switch to another engine it would name the old one's versions under the new one's name.
                Msg::Update(e, r) => if e == engine() { self.update = r.ok().filter(|u| u.newer); },
                Msg::TenderUpdate(r) => self.tender_update = r.ok().filter(|u| u.newer),
                Msg::TenderInstalled(r) => {
                    self.installing = false;
                    match r {
                        Ok(()) => { self.quitting = true; ctx.send_viewport_cmd(egui::ViewportCommand::Close); }
                        Err(e) => self.say(Err(e)),
                    }
                }
                Msg::Upgrading(l) => self.upgrading = Some(l),
                Msg::Upgraded(r) => {
                    self.busy = self.busy.saturating_sub(1);
                    self.upgrading = None;
                    if r.is_ok() { self.update = None; self.force = true; }
                    self.say(r);
                }
                Msg::Done(r, id) => {
                    self.busy = self.busy.saturating_sub(1);
                    let form = self.held.iter_mut().find(|h| h.id == id).and_then(|h| { h.ended = Some(self.seq); h.form.take() });
                    if let (Err(e), Some(f)) = (&r, form) && self.run.is_none() { self.run = Some(RunForm { error: e.clone(), ..f }); }
                    self.say(r);
                    (self.force, self.last_ps) = (true, None); // refresh right away
                }
                Msg::Pulling(id, l) => if let Some(p) = self.pulls.iter_mut().find(|p| p.id == id) { p.line = l; },
                Msg::Pulled(id, r) => {
                    self.busy = self.busy.saturating_sub(1);
                    let Some(i) = self.pulls.iter().position(|p| p.id == id) else { continue };
                    let p = self.pulls.remove(i);
                    let cancelled = r.is_err() && p.stop.load(std::sync::atomic::Ordering::Relaxed);
                    self.say(if cancelled { Ok(tf!("Cancelled pulling {name}", name = p.image)) } else { r.map(|_| tf!("Pulled {name}", name = p.image)) });
                    self.neutral = cancelled;
                    self.force = true;
                }
                Msg::WslStopped(r) => {
                    self.busy = self.busy.saturating_sub(1);
                    self.stopping_wsl = false;
                    self.force = true;
                    let same = podman::is_wsl() && !self.detecting; // else the user picked another engine meanwhile
                    if same {
                        self.generation += 1; // what was asked for before the stop can only be an error now
                        (self.fetching, self.stats_fetching, self.df) = (false, false, None);
                    }
                    match r {
                        Ok(d) => {
                            self.say(Ok(tf!("Stopped WSL distro {d}", d = d)));
                            if same { self.data.clear(); self.stats.clear(); self.held.clear(); self.offline = None; self.wsl_stopped = Some(d); }
                        }
                        Err(e) => self.say(Err(e)),
                    }
                }
                // A detection the user overtook by picking an engine (or connection) must not undo that pick.
                Msg::Engine(generation, _, _) if generation != self.generation => {}
                Msg::Engine(_, e, bin) => {
                    if e != engine() { (self.update, self.update_checked) = (None, false); }
                    if let Some(b) = bin { podman::set_binary(&b); }
                    podman::set_engine(e);
                    podman::keep_wsl_alive();
                    self.detecting = false;
                    self.force = true;
                    self.check_update(ctx);
                    self.fetch_conns(ctx);
                }
                Msg::Conns(e, r) => if e == engine() { self.conns = Some(r); },
                Msg::Text(title, r) => {
                    if let Some(v) = self.viewer.as_mut().filter(|v| v.title == title) {
                        (v.loading, v.last) = (false, Instant::now()); // the 2 s of Follow count from the answer, so slow reloads never overlap
                        match r {
                            Ok(text) => { v.error.clear(); if v.text != text { v.text = text; v.update(); } }
                            Err(e) => (v.error, v.follow) = (e, false),
                        }
                    }
                }
                // An answer to an older test, or for a path that was changed meanwhile, means nothing.
                Msg::Tested(id, r) => if let Some((_, path)) = self.testing.take_if(|x| x.0 == id) && path == self.path_edit.trim() { self.tested = Some(r); },
            }
        }
    }

    /// Ctrl/⌘+F, F5 or Ctrl/⌘+R, and Esc. Runs before anything is drawn and consumes the keys, so a text field never sees them.
    fn keys(&mut self, ctx: &egui::Context) {
        // Read from Tender's own state, not egui's layer order: that keeps every window ever shown, closed ones included.
        // A dialog blocks the rest of the window, so at most one shows, and it is above the log window. A Run form that came back
        // with an error waits until the others are closed.
        let above = self.confirm.is_some() || self.rename.is_some() || self.machine.is_some() || self.ask.is_some();
        let dialog = above || self.run.is_some();
        if !dialog && ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::F)) {
            ctx.memory_mut(|m| m.request_focus(egui::Id::unique(if self.viewer.is_some() { "viewer-find" } else { "filter" })));
        }
        if !dialog && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::F5) || i.consume_key(egui::Modifiers::COMMAND, egui::Key::R)) {
            match self.viewer.as_ref().map(|v| (v.title.clone(), v.logs_of.clone(), v.loading)) {
                Some((title, Some(id), false)) => self.view(ctx, title, Some(id.clone()), vec!["logs".into(), id]),
                Some(_) => {} // already loading, or nothing that changes
                None => self.refresh(ctx),
            }
        }
        // Esc closes the dialog, else the log window, else ends a selection; with none of them it is left to the text fields.
        // An open menu comes before all of them, and closes itself.
        if !egui::Popup::is_any_open(ctx) && (dialog || self.viewer.is_some() || !self.selected.is_empty()) && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            if above { (self.confirm, self.rename, self.machine, self.ask) = (None, None, None, None); }
            else if dialog { self.run = None; }
            else if self.viewer.is_some() { self.viewer = None; }
            else { self.selected.clear(); }
        }
    }

    fn apply(&mut self, ctx: &egui::Context, act: Act) {
        match act {
            Act::Exec(a, done) => self.exec(ctx, a, done),
            Act::Confirm(m, a, done, verb) => self.confirm = Some((m, a, done, verb)),
            Act::Remove(keys, args, done) => {
                self.selected.retain(|id| !keys.contains(&format!("c:{id}")));
                self.pending.push(Pending { tab: self.tab, keys, args, done, due: Instant::now() + Duration::from_secs(UNDO_SECS) });
                ctx.request_repaint();
            }
            Act::Logs(id, name) => self.view(ctx, tf!("Logs · {name}", name = name), Some(id.clone()), vec!["logs".into(), id]),
            Act::Inspect(t, a) => self.view(ctx, tf!("Inspect · {name}", name = t), None, a),
            Act::Shell(id) => {
                self.busy += 1;
                let (tx, ctx) = (self.tx.clone(), ctx.clone());
                std::thread::spawn(move || {
                    let _ = tx.send(Msg::Done(podman::open_shell(&id).map(|_| tf!("Opened a shell in {id}", id = &id[..12.min(id.len())])), 0));
                    ctx.request_repaint();
                });
            }
            Act::Rename(id, old) => self.rename = Some(RenameForm { id, text: old.clone(), old, tried: false, focus: true }),
            Act::Ask(kind) => self.ask = Some((kind, String::new())),
            Act::NewMachine => self.machine = Some(new_machine_form()),
            Act::Run(image) => self.run = Some(RunForm { image, ..Default::default() }),
            // Empty args mark this confirm as "stop the distro" rather than a CLI command.
            Act::StopWsl => self.confirm = Some((t("Stop the WSL distro the engine runs in? Every container in it stops; they start again with the distro.").into(), vec![], String::new(), t("Stop").into())),
        }
    }
}

impl eframe::App for App {
    /// Runs before every `ui`, and alone while the window is hidden (see the tray): so replies and Undo timers keep going.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.drain(ctx);
        if let Some(e) = SAVE_ERROR.get() && !std::mem::replace(&mut self.save_error_told, true) { self.say(Err(tf!("Could not save the settings: {error}", error = e))); }
        // The close button hides the window to the tray; only Quit (or no tray at all) ends the app.
        if self.tray.is_some() && !self.quitting && ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            self.hidden_to_tray = true;
        }
        while let Ok(c) = self.tray_rx.try_recv() {
            match c {
                tray::Cmd::Open => {
                    self.hidden_to_tray = false;
                    for cmd in [egui::ViewportCommand::Visible(true), egui::ViewportCommand::Minimized(false), egui::ViewportCommand::Focus] { ctx.send_viewport_cmd(cmd); }
                }
                // Asking a stopped distro for its containers would start them all.
                tray::Cmd::StopAll if self.stopping_wsl || self.wsl_stopped.is_some() => self.say(Ok(t("No containers are running").into())),
                // Until then the commands would go to an engine that may not be the one found.
                tray::Cmd::StopAll if self.detecting => self.say(Err(t("Nothing was stopped: Tender is still looking for a container engine").into())),
                tray::Cmd::StopAll => {
                    self.busy += 1;
                    let (tx, ctx) = (self.tx.clone(), ctx.clone());
                    std::thread::spawn(move || {
                        // A fresh list: the one there is can be `IDLE_PS` old while the window is hidden in the tray.
                        let r = podman::json(&["ps", "-a", "--format", "json"]).and_then(|v| {
                            let running = ids_where(Some(&v), podman::can_stop);
                            if running.is_empty() { return Ok(t("No containers are running").into()); }
                            let all = podman::with_infra(Some(&v), running.clone());
                            let args: Vec<&str> = std::iter::once("stop").chain(all.iter().map(String::as_str)).collect();
                            podman::run(&args).map(|_| tf!("Stopped {n} containers", n = running.len()))
                        });
                        let _ = tx.send(Msg::Done(r, 0));
                        ctx.request_repaint();
                    });
                }
                // on_exit runs the pending removes.
                tray::Cmd::Quit => { self.quitting = true; ctx.send_viewport_cmd(egui::ViewportCommand::Close); ctx.request_repaint(); }
            }
        }
        if let Some(tray) = &self.tray {
            let total = self.data.get(&Tab::Containers).and_then(Value::as_array).map_or(0, Vec::len);
            // A container in its Undo window is already gone as far as the user is concerned.
            let hidden = self.hidden();
            let running = ids_where(self.data.get(&Tab::Containers), |s| s == "running").into_iter().filter(|id| !hidden.contains(&format!("c:{id}"))).count();
            let total = total - self.data.get(&Tab::Containers).and_then(Value::as_array).into_iter().flatten().filter(|c| hidden.contains(&format!("c:{}", s(c, "Id")))).count();
            let tip = tf!("Tender · {running} of {total} running", running = running, total = total);
            if tip != self.tray_tip { tray.set_tooltip(&tip); self.tray_tip = tip; }
        }
        // That tooltip needs the container list also while no page asks for it. Refresh Off means no polling here either.
        // Nor with a CLI in WSL: after a `wsl --shutdown` outside Tender even a list would boot the distro and its containers. There
        // it is read only right after a command of Tender's own (`last_ps` is None), when the distro runs anyway.
        let away = self.away(ctx);
        if self.tray.is_some() && self.cfg.refresh > 0 && !self.asleep() && (self.last_ps.is_none() || !podman::is_wsl()) && (away || self.tab != Tab::Containers && ctx.input(|i| i.viewport().focused.unwrap_or(true))) {
            let left = self.last_ps.map_or(Duration::ZERO, |at| IDLE_PS.saturating_sub(at.elapsed()));
            if left.is_zero() { self.fetch(ctx, Tab::Containers, false); }
            ctx.request_repaint_after(if left.is_zero() { IDLE_PS } else { left });
        }
        let now = Instant::now();
        let (due, wait): (Vec<_>, Vec<_>) = std::mem::take(&mut self.pending).into_iter().partition(|p| p.due <= now);
        self.pending = wait;
        for p in due { self.launch(ctx, p.tab, p.args, p.done, p.keys, None); }
        if let Some(next) = self.pending.iter().map(|p| p.due).min() { ctx.request_repaint_after(next.saturating_duration_since(now)); }
    }

    /// Whatever way Tender ends, removes still in their Undo window run first, side by side, each given `FLUSH_SECS`.
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        std::thread::scope(|sc| for p in &self.pending { sc.spawn(|| podman::run_within(&p.args.iter().map(String::as_str).collect::<Vec<_>>(), FLUSH_SECS)); });
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        // Windows keeps drawing a window that is hidden in the tray, and with it an open log window would keep following.
        if cfg!(windows) && self.away(&ctx) { return; }
        let zoom = ctx.zoom_factor();
        if zoom != self.zoom_seen {
            self.zoom_seen = zoom;
            let z = zoom.clamp(0.7, 2.0);
            ctx.set_zoom_factor(z);
            if z != self.cfg.zoom { self.cfg.zoom = z; self.cfg.save(); }
        }
        self.keys(&ctx);
        // Successes fade; errors stay (they have a Details button). The 1 s repaint below makes this happen while idle. "Updating…" lasts as long as the update.
        if self.upgrading.is_none() && self.status.as_ref().is_some_and(|(ok, _, at)| *ok && at.elapsed() >= Duration::from_secs(6)) { self.status = None; }
        let is_podman = engine() == Engine::Podman;
        if !is_podman && matches!(self.tab, Tab::Pods | Tab::Machines) { self.tab = Tab::Containers; }
        // Poll only the visible tab, and only while the window is focused: keeps CPU and RAM near zero.
        let focused = ctx.input(|i| i.viewport().focused.unwrap_or(true));
        let due = self.cfg.refresh > 0 && focused && self.last_fetch.elapsed() >= Duration::from_secs(self.cfg.refresh);
        let first = !self.data.contains_key(&self.tab);
        let wait = self.fetch_at.saturating_duration_since(Instant::now());
        // A failed list leaves no data either, so while the engine is out of reach only the timer and Refresh ask again.
        if self.tab == Tab::Settings || self.asleep() || self.fetching || !(self.force || due || first && self.offline.is_none()) {
        } else if !wait.is_zero() { ctx.request_repaint_after(wait); } else {
            let full = self.force || first;
            self.force = false;
            self.fetch(&ctx, self.tab, full);
            // The sidebar pulse lives on every tab, but only Containers and System need it fresh.
            let hot = matches!(self.tab, Tab::Containers | Tab::System);
            if !self.stats_fetching && (hot || self.hist.is_empty() || self.last_stats.elapsed() >= Duration::from_secs(15)) { self.fetch_stats(&ctx); }
        }
        ctx.request_repaint_after(Duration::from_secs(1));

        let mut act: Option<Act> = None;
        let mut switch: Option<Tab> = None;
        let mut refresh = false;
        let running = self.data.get(&Tab::Containers).map(|l| ids_where(Some(l), |s| s == "running").len());
        let known = running.filter(|_| self.offline.is_none()); // None until the first list, so that no page says "Nothing running" too early

        let dark = ctx.theme() == egui::Theme::Dark;
        let p = pal(dark);
        let mut toggle_theme: Option<egui::ThemePreference> = None;
        // At the minimum window size with a big interface size the content would be squeezed; the sidebar gives some room back.
        let narrow = ctx.content_rect().width() < 600.0;
        let mut spots: Vec<(Tab, egui::Rect)> = vec![];
        egui::Panel::left("nav")
            .exact_size(if narrow { 176.0 } else { 216.0 })
            .resizable(false)
            .frame(egui::Frame::new().fill(p.sidebar).inner_margin(egui::Margin::symmetric(12, 14)))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(egui::vec2(28.0, 28.0), egui::Sense::hover());
                    ui.painter().rect_filled(r, 8.0, p.accent);
                    icons::paint(ui.painter(), Icon::Hull, r.center(), 18.0, p.on_accent);
                    ui.label(semi("Tender", 17.0));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let (tip, to) = if dark { (t("Switch to the light theme"), egui::ThemePreference::Light) } else { (t("Switch to the dark theme"), egui::ThemePreference::Dark) };
                        if theme_button(ui, dark, tip) { toggle_theme = Some(to); }
                    });
                });
                ui.add_space(16.0);
                ui.spacing_mut().item_spacing.y = 2.0;
                // The active item's highlight is painted into this slot, behind the items, and slides between them.
                let slot = ui.painter().add(egui::Shape::Noop);
                for tb in TABS {
                    if !is_podman && matches!(tb, Tab::Pods | Tab::Machines) { continue; }
                    let badge = running.filter(|n| tb == Tab::Containers && *n > 0);
                    spots.push((tb, nav_item(ui, &p, tb, tab_icon(tb), tab_name(tb), badge, self.tab, &mut switch)));
                }
                ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                    spots.push((Tab::Settings, nav_item(ui, &p, Tab::Settings, tab_icon(Tab::Settings), tab_name(Tab::Settings), None, self.tab, &mut switch)));
                    ui.add_space(8.0);
                    let room = ui.available_height();
                    let h = if room >= PULSE_FULL + 8.0 { PULSE_FULL } else if room >= PULSE_COMPACT + 8.0 { PULSE_COMPACT } else { 0.0 };
                    if h > 0.0 { pulse(ui, &totals(self.stats.values()), known, &self.hist, h); }
                });
                if let Some((_, r)) = spots.iter().find(|(t, _)| *t == self.tab) {
                    // It slides to another item, but sticks to its own when that moves with the window's height.
                    let h = ui.max_rect().height();
                    let slide = if std::mem::replace(&mut self.nav_h, h) == h { 0.18 } else { 0.0 };
                    let y = ctx.animate_value_with_time(egui::Id::unique("nav-indicator"), r.top(), slide);
                    let on = egui::Rect::from_min_size(egui::pos2(r.left(), y), r.size());
                    let bar = egui::Rect::from_center_size(egui::pos2(on.left() + 1.5, on.center().y), egui::vec2(3.0, 16.0));
                    ui.painter().set(slot, egui::Shape::Vec(vec![
                        egui::epaint::RectShape::new(on, 8.0, p.surface, egui::Stroke::new(1.0, Palette::tint(p.border, 0.8)), egui::StrokeKind::Inside).into(),
                        egui::epaint::RectShape::filled(bar, 2.0, p.accent).into(),
                    ]));
                }
            });

        let mut details: Option<String> = None;
        let mut hide_error = false;
        egui::Panel::bottom("status").frame(egui::Frame::new().fill(p.sidebar).inner_margin(egui::Margin::symmetric(16, 5))).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.set_min_height(18.0);
                // Right to left: the engine, then the rest gets the room that is left.
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(RichText::new(engine().label()).size(12.0).color(p.muted));
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        let conn = podman::connection();
                        if !conn.is_empty() {
                            egui::Frame::new().fill(Palette::tint(p.accent, 0.14)).corner_radius(9).inner_margin(egui::Margin::symmetric(8, 1)).show(ui, |ui| {
                                ui.label(RichText::new(tf!("Connection: {name}", name = conn)).size(11.5).color(p.accent_ink));
                            }).response.on_hover_text(t("Every command goes to this connection; change it in Settings"));
                        }
                        if self.busy > 0 { spin(ui); ui.label(RichText::new(t("Working…")).size(12.5)); }
                        match &self.status {
                            Some((ok, m, _)) => {
                                if !*ok && ui.link(RichText::new(t("Details")).size(12.5)).on_hover_text(t("Show the full error")).clicked() { details = Some(m.clone()); }
                                if !*ok && ui.link(RichText::new(t("Dismiss")).size(12.5)).on_hover_text(t("Hide this error")).clicked() { hide_error = true; }
                                ui.add(egui::Label::new(RichText::new(m.lines().next().unwrap_or("")).size(12.5).color(if !*ok { p.danger } else if self.neutral { p.text } else { p.running })).truncate());
                            }
                            None if self.offline.is_some() => { ui.label(RichText::new(tf!("{engine} not reachable", engine = engine().label())).size(12.5).color(p.danger)); }
                            None if self.busy > 0 || self.detecting => {}
                            None => { ui.label(RichText::new(t("Ready")).size(12.5).color(p.muted)); }
                        }
                    });
                });
            });
        });

        if hide_error { self.status = None; }
        let floor = ui.available_rect_before_wrap().bottom(); // where the footer starts

        let mut dismiss = false;
        let mut upgrade = false;
        let (mut tender_later, mut tender_install) = (false, false);
        let mut new_machine = false;
        egui::CentralPanel::default().frame(egui::Frame::new().fill(p.bg).inner_margin(egui::Margin::symmetric(24, 18))).show(ui, |ui| {
            if self.installing {
                banner(ui, p.warn, Icon::Refresh, semi(t("Downloading the new Tender…"), 13.0), |ui| { spin(ui); });
            } else if let Some(u) = &self.tender_update {
                let text = tf!("Tender {latest} is available (you have {current}).", latest = u.latest, current = u.current);
                banner(ui, p.warn, Icon::Info, RichText::new(text), |ui| {
                    if action(ui, t("Later"), t("Hide until next launch"), Tone::Neutral) { tender_later = true; }
                    if selfupdate::can_install() && action(ui, &tf!("Update to {latest}", latest = u.latest), t("Downloads and installs it, then restarts Tender"), Tone::Primary) { tender_install = true; }
                    if action(ui, t("What's new"), t("Open the release page"), Tone::Neutral) { podman::open_url(&u.url); }
                });
            }
            if let Some(l) = &self.upgrading {
                let text = format!("{}  {}", tf!("Updating {engine}…", engine = engine().label()), l);
                banner(ui, p.warn, Icon::Refresh, semi(text, 13.0), |ui| { spin(ui); });
            } else if let Some(u) = &self.update {
                let text = tf!("{engine} {latest} is available (you have {current}).", engine = engine().label(), latest = u.latest, current = u.current);
                banner(ui, p.warn, Icon::Info, RichText::new(text), |ui| {
                    if action(ui, t("Later"), t("Hide until next launch"), Tone::Neutral) { dismiss = true; }
                    if podman::can_upgrade() && action(ui, t("Update"), &podman::upgrade_hint(), Tone::Primary) { upgrade = true; }
                    if !u.url.is_empty() && action(ui, t("What's new"), t("Open the release page"), Tone::Neutral) { podman::open_url(&u.url); }
                });
            }
            for pull in &self.pulls {
                use std::sync::atomic::Ordering::Relaxed;
                let stopping = pull.stop.load(Relaxed);
                let text = format!("{}  {}", if stopping { tf!("Cancelling {image}…", image = pull.image) } else { tf!("Pulling {image}…", image = pull.image) }, pull.line);
                let text = one_line(ui, &text, strong(13.0), ui.available_width() - 180.0);
                banner(ui, p.accent, Icon::Images, semi(text, 13.0), |ui| {
                    if ui.add_enabled_ui(!stopping, |ui| action(ui, t("Cancel"), t("Stop pulling this image"), Tone::Neutral)).inner { pull.stop.store(true, Relaxed); }
                    spin(ui);
                });
            }
            if (self.detecting || self.stopping_wsl) && self.tab != Tab::Settings {
                ui.horizontal(|ui| { spin(ui); ui.label(if self.detecting { t("Looking for a container engine…") } else { t("Stopping the WSL distro…") }); });
                return;
            }
            if let Some(d) = self.wsl_stopped.clone() {
                let text = tf!("WSL distro {d} is stopped. Tender does not start it until you ask.", d = d);
                banner(ui, p.warn, Icon::Warn, RichText::new(text), |ui| {
                    if action(ui, t("Start distro"), t("Start it again, with its containers"), Tone::Primary) {
                        self.wsl_stopped = None;
                        podman::keep_wsl_alive();
                        self.force = true;
                        self.fetch_conns(&ctx);
                    }
                });
                if self.tab != Tab::Settings { return; }
            }
            if let Some(e) = &self.offline {
                // Two very different first-run problems: no CLI at all, or a CLI with no engine to talk to.
                let label = engine().label();
                let missing = e.starts_with(&podman::not_found_prefix());
                let slow = no_answer(e);
                let mut text = if missing || slow { e.clone() } else { tf!("{label} is not reachable: {reason}", label = label, reason = e.lines().next().unwrap_or("")) };
                if missing {
                    text = format!("{text}\n{}", t("Tender works with Podman, Docker and nerdctl. Pick one in Settings."));
                } else if !is_podman && !slow {
                    text = format!("{text}\n{}", if engine() == Engine::Docker { t("Start Docker Desktop, Colima, OrbStack or Rancher Desktop, then Refresh.") } else { t("Start Rancher Desktop (containerd), Finch or Lima, then Refresh.") });
                }
                banner(ui, p.danger, Icon::Warn, RichText::new(text), |ui| {
                    if missing {
                        if action(ui, t("Open Settings"), t("Choose the engine or set the path to its CLI"), Tone::Neutral) { switch = Some(Tab::Settings); }
                    } else if is_podman && !slow {
                        if action(ui, t("New machine"), t("Create a Podman machine"), Tone::Neutral) { new_machine = true; }
                        if action(ui, t("Start default machine"), "podman machine start", Tone::Primary) { act = Some(Act::Exec(vec!["machine".into(), "start".into()], t("Started the default machine").into())); }
                    } else if action(ui, t("Refresh"), t("Try again"), Tone::Primary) { refresh = true; }
                });
            }
            let title = tab_name(self.tab);
            let has_filter = matches!(self.tab, Tab::Containers | Tab::Images | Tab::Volumes | Tab::Networks | Tab::Pods);
            // The search field shares the title's line when there is room, otherwise it gets its own.
            let inline = ui.available_width() >= 560.0;
            let fid = egui::Id::unique("filter");
            ui.horizontal(|ui| {
                ui.label(semi(title, 22.0));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if self.tab == Tab::Settings { return; }
                    match self.tab {
                        Tab::Containers => { if action(ui, t("+ Run image"), t("Run a container from an image"), Tone::Primary) { act = Some(Act::Run(String::new())); } }
                        Tab::Images => { if action(ui, t("Pull image"), t("Download an image"), Tone::Primary) { self.ask = Some((Ask::Pull, String::new())); } }
                        Tab::Volumes => { if action(ui, t("+ New volume"), t("Create a volume"), Tone::Primary) { self.ask = Some((Ask::Volume, String::new())); } }
                        Tab::Networks => { if action(ui, t("+ New network"), t("Create a network"), Tone::Primary) { self.ask = Some((Ask::Network, String::new())); } }
                        Tab::Machines
                            if action(ui, t("+ New machine"), t("Create a Podman virtual machine"), Tone::Primary) => {
                                self.machine = Some(new_machine_form());
                            }
                        _ => {}
                    }
                    if icon_button(ui, Icon::Refresh, t("Reload this list now"), true) { refresh = true; }
                    if has_filter && inline { search_box(ui, &mut self.filter, fid, t("Filter…"), 190.0, p.surface); }
                });
            });
            if has_filter && !inline {
                ui.add_space(6.0);
                let w = ui.available_width();
                search_box(ui, &mut self.filter, fid, t("Filter…"), w, p.surface);
            }
            ui.add_space(10.0);
            let f = self.filter.to_lowercase();
            if self.tab == Tab::Settings {
                egui::ScrollArea::vertical().id_salt(self.tab as u8).auto_shrink(false).show(ui, |ui| self.settings_page(ui));
                return;
            }
            // Stale rows under the error banner would show an engine that is down as running. Without an answer it may well be up.
            if self.offline.as_ref().is_some_and(|e| !no_answer(e)) { return; }
            if !self.data.contains_key(&self.tab) { if self.offline.is_none() { loading(ui); } return; }
            let (hidden, working) = (self.hidden(), self.working());
            // Which key the removes of this tab use; "-" matches nothing.
            let (prefix, field) = match self.tab { Tab::Containers => ("c:", "Id"), Tab::Volumes => ("v:", "Name"), Tab::Networks => ("n:", "name"), _ => ("-", "") };
            let rows = without_pending(self.data.get(&self.tab).and_then(Value::as_array).map_or(&[], Vec::as_slice), prefix, field, &hidden);
            let rows: &[Value] = &rows;
            if self.tab == Tab::Containers && !rows.is_empty() {
                // State segments on the left, the bulk bar on the right of the same line; when they do not both fit, the bar goes below.
                let selecting = !self.selected.is_empty();
                let todo = if selecting { bulk_targets(rows, &f, self.state_filter, &self.selected) } else { Targets::default() };
                let same_line = ui.available_width() >= pills_width(ui, rows) + 440.0;
                ui.horizontal(|ui| {
                    pills(ui, rows, &mut self.state_filter);
                    if selecting && same_line { ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| bulk_bar(ui, &todo, &mut self.selected, &mut act)); }
                });
                if selecting && !same_line {
                    ui.add_space(6.0);
                    ui.horizontal(|ui| ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| bulk_bar(ui, &todo, &mut self.selected, &mut act)));
                }
                ui.add_space(10.0);
            }
            egui::ScrollArea::vertical().id_salt(self.tab as u8).auto_shrink(false).show(ui, |ui| {
                match self.tab {
                    Tab::Settings => {}
                    Tab::Containers => containers(ui, rows, &f, self.state_filter, &self.stats, &working, &mut self.selected, &mut act),
                    Tab::Images => images(ui, rows, &f, &hidden, &mut act),
                    Tab::Volumes => volumes(ui, rows, &f, &mut act),
                    Tab::Networks => networks(ui, rows, &f, &mut act),
                    Tab::Pods => pods(ui, rows, &f, &working, &mut act),
                    Tab::Machines => machines(ui, rows, &working, &mut act),
                    Tab::System => system(ui, self.data.get(&Tab::System), &self.stats, known, &self.hist, &mut act),
                }
                ui.add_space(self.toasts.len() as f32 * (TOAST_H + TOAST_GAP)); // so the last rows can be scrolled out from under them
            });
        });

        // Undo: floating toasts at the bottom right, newest nearest the status line. Each one fades in and counts down in a thin bar,
        // then fades out while the others close the gap, after Undo as well as when its time is up.
        let now = Instant::now();
        for p in &self.pending {
            if !self.toasts.iter().any(|t| t.due == p.due) { self.toasts.push(Toast { text: p.done.clone(), due: p.due, gone: None }); }
        }
        for t in &mut self.toasts { if t.gone.is_none() && !self.pending.iter().any(|p| p.due == t.due) { t.gone = Some(now); } }
        self.toasts.retain(|t| t.gone.is_none_or(|at| now - at < TOAST_OUT));
        if !self.toasts.is_empty() {
            let mut undo: Option<Instant> = None;
            let left = |t: &Toast| t.due.saturating_duration_since(now).as_secs_f32();
            // How much of a toast there is: 0 to 1 while it comes, 1 to 0 while it goes.
            let part = |t: &Toast| {
                let k = t.gone.map_or_else(|| (UNDO_SECS as f32 - left(t)) / 0.2, |at| 1.0 - (now - at).div_duration_f32(TOAST_OUT));
                1.0 - (1.0 - k.clamp(0.0, 1.0)).powi(3)
            };
            let width = (ctx.content_rect().width() - 32.0).clamp(200.0, 360.0);
            let height: f32 = self.toasts.iter().map(|t| (TOAST_H + TOAST_GAP) * part(t)).sum();
            // Placed by hand: an anchored area follows its size one frame late, so a new toast would jump into the footer.
            let at = egui::pos2(ctx.content_rect().right() - 16.0 - width, floor - TOAST_GAP - height);
            egui::Area::new(egui::Id::unique("toasts")).order(egui::Order::Foreground).fixed_pos(at).show(&ctx, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for x in &self.toasts {
                    let k = part(x);
                    let (slot, _) = ui.allocate_exact_size(egui::vec2(width, (TOAST_H + TOAST_GAP) * k), egui::Sense::hover());
                    let r = egui::Rect::from_min_size(egui::pos2(slot.left(), slot.bottom() - TOAST_GAP - TOAST_H), egui::vec2(width, TOAST_H));
                    if toast(&mut ui.new_child(egui::UiBuilder::new().max_rect(r)), &p, &x.text, left(x), k) && x.gone.is_none() { undo = Some(x.due); }
                    if k < 1.0 { ctx.request_repaint(); }
                }
            });
            if let Some(due) = undo { self.pending.retain(|p| p.due != due); }
            ctx.request_repaint_after(Duration::from_millis(33));
        }

        if dismiss { self.update = None; }
        if tender_later { self.tender_update = None; }
        // Its banner is replaced while this runs, and is back if it fails.
        if tender_install && let Some(url) = self.tender_update.as_ref().map(|u| u.url.clone()) {
            self.installing = true;
            let (tx, ctx) = (self.tx.clone(), ctx.clone());
            std::thread::spawn(move || {
                let _ = tx.send(Msg::TenderInstalled(selfupdate::install(&url)));
                ctx.request_repaint();
            });
        }
        if upgrade {
            self.busy += 1;
            self.say(Ok(tf!("Updating {engine}…", engine = engine().label())));
            self.upgrading = Some(t("Starting…").into()); // its banner replaces the one with the button, which is back if it fails
            let (tx, ctx) = (self.tx.clone(), ctx.clone());
            std::thread::spawn(move || {
                let r = podman::upgrade_cli(|l| { let _ = tx.send(Msg::Upgrading(l)); ctx.request_repaint(); });
                let _ = tx.send(Msg::Upgraded(r));
                ctx.request_repaint();
            });
        }
        if new_machine { self.machine = Some(new_machine_form()); }
        if let Some(d) = details { self.viewer = Some(Viewer::new(t("Error details").into(), d, None)); }
        self.dialogs(&ctx);
        if let Some(a) = act { self.apply(&ctx, a); }
        if let Some(p) = toggle_theme { self.cfg.theme = p; apply_theme(&ctx, p); self.cfg.save(); }
        if let Some(t) = switch.filter(|t| *t != self.tab) {
            let now = Instant::now();
            self.fetch_at = if now < self.fetch_at + SETTLE { now + SETTLE } else { now };
            self.tab = t; self.filter.clear(); self.force = true; self.fetching = false; self.fetch_conns(&ctx); if t == Tab::Settings { self.read_login(); }
        } else if refresh || switch.is_some() { self.refresh(&ctx); }
    }
}

fn tab_icon(tab: Tab) -> Icon {
    match tab {
        Tab::Containers => Icon::Containers, Tab::Images => Icon::Images, Tab::Volumes => Icon::Volumes, Tab::Networks => Icon::Networks,
        Tab::Pods => Icon::Pods, Tab::Machines => Icon::Machines, Tab::System => Icon::System, Tab::Settings => Icon::Settings,
    }
}

/// One sidebar entry: icon, label, an optional count pill. Returns its rectangle (the highlight slides to it).
#[allow(clippy::too_many_arguments)]
fn nav_item(ui: &mut egui::Ui, p: &Palette, tab: Tab, icon: Icon, label: &str, badge: Option<usize>, cur: Tab, switch: &mut Option<Tab>) -> egui::Rect {
    let on = cur == tab;
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 34.0), egui::Sense::click());
    let hv = ui.ctx().animate_bool_with_time(resp.id, resp.hovered() && !on, 0.12);
    if hv > 0.0 { ui.painter().rect_filled(rect, 8.0, Palette::tint(p.text, 0.07 * hv)); }
    let cy = rect.center().y;
    let icon_col = if on { p.accent } else { p.muted.lerp_to_gamma(p.text, hv) };
    icons::paint(ui.painter(), icon, egui::pos2(rect.left() + 19.0, cy), 16.0, icon_col);
    let font = if on { strong(13.5) } else { egui::FontId::proportional(13.5) };
    ui.painter().text(egui::pos2(rect.left() + 38.0, cy), egui::Align2::LEFT_CENTER, label, font, if on { p.text } else { p.text.gamma_multiply(0.82 + 0.18 * hv) });
    if let Some(n) = badge {
        let txt = n.to_string();
        let g = ui.painter().layout_no_wrap(txt, strong(11.0), p.accent_ink);
        let w = (g.size().x + 14.0).max(22.0);
        let pill = egui::Rect::from_center_size(egui::pos2(rect.right() - 10.0 - w / 2.0, cy), egui::vec2(w, 18.0));
        ui.painter().rect_filled(pill, 9.0, Palette::tint(p.accent, 0.16));
        ui.painter().galley(pill.center() - g.size() / 2.0, g, p.accent_ink);
    }
    focus_ring(ui, &resp, 8.0);
    if resp.clicked() { *switch = Some(tab); }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    rect
}

/// `text` cut with an ellipsis so that it fits `width` on one line.
fn one_line(ui: &egui::Ui, text: &str, font: egui::FontId, width: f32) -> String {
    let mut job = egui::text::LayoutJob::simple_singleline(text.into(), font, Color32::WHITE);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width.max(1.0));
    ui.painter().layout_job(job).rows.first().map(|r| r.text()).unwrap_or_default()
}

/// One Undo toast; true when Undo was pressed. `left` is the seconds still to go (of `UNDO_SECS`), `k` its opacity.
fn toast(ui: &mut egui::Ui, p: &Palette, text: &str, left: f32, k: f32) -> bool {
    let mut undo = false;
    ui.scope(|ui| {
        ui.set_opacity(k);
        let shadow = egui::Shadow { offset: [0, 8], blur: 24, spread: 0, color: Color32::from_black_alpha(if ui.visuals().dark_mode { 130 } else { 40 }) };
        let r = egui::Frame::new().fill(p.surface).stroke(egui::Stroke::new(1.0, p.border)).corner_radius(12).shadow(shadow)
            .inner_margin(egui::Margin { left: 14, right: 10, top: 9, bottom: 12 })
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if action_s(ui, t("Undo"), t("Bring it back; nothing is removed"), Tone::Soft) { undo = true; }
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| { ui.add(egui::Label::new(RichText::new(text).color(p.text)).truncate()); });
                    });
                });
            });
        let rect = r.response.rect;
        let track = egui::Rect::from_min_max(egui::pos2(rect.left() + 14.0, rect.bottom() - 7.0), egui::pos2(rect.right() - 14.0, rect.bottom() - 5.0));
        let fill = egui::Rect::from_min_size(track.min, egui::vec2(track.width() * (left / UNDO_SECS as f32).clamp(0.0, 1.0), track.height()));
        ui.painter().rect_filled(track, 1.0, Palette::tint(p.accent, 0.15));
        ui.painter().rect_filled(fill, 1.0, p.accent);
    });
    undo
}

/// A settings row whose control is a segmented control; returns the segment picked.
fn seg_row(ui: &mut egui::Ui, label: &str, help: &str, names: &[String], cur: usize) -> Option<usize> {
    let items: Vec<(String, Option<usize>)> = names.iter().map(|n| (n.clone(), None)).collect();
    let w = seg_width(ui, &items, 12.0);
    let mut picked = None;
    setting_row(ui, label, help, w, |ui| picked = segmented(ui, label, &items, cur));
    picked
}

/// The "command" of the confirm dialog that resets the settings; no CLI has such a verb.
const RESET: &str = "reset-settings";

/// The open dialog and its problems. Nothing is shown until the main button was pressed once; from then on each message sits under its field.
#[derive(Default)]
struct Check { key: &'static str, tried: bool, /// Move the cursor: to the first field when the dialog opens, to the first wrong one after a try.
    focus: bool }

impl Check {
    /// Call after drawing a field, with what is wrong with it.
    fn field(&mut self, ui: &mut egui::Ui, r: &egui::Response, problem: Option<&str>) {
        let mut rect = r.rect;
        // `vertical`, because the text of a `columns` cell is justified.
        if self.tried && let Some(m) = problem { rect.max.y = ui.vertical(|ui| ui.label(RichText::new(m).size(12.0).color(theme::pal_of(ui).danger))).response.rect.bottom(); }
        if self.focus && (!self.tried || problem.is_some()) {
            self.focus = false;
            r.request_focus();
            rect.min.y -= 24.0; // its label
            ui.scroll_to_rect(rect, None);
        }
    }

    /// The main button was pressed with something wrong.
    fn fail(&mut self, ctx: &egui::Context) { (self.tried, self.focus) = (true, true); ctx.request_repaint(); }
}

#[derive(PartialEq)]
enum Answer { None, /// The main button, or Enter.
    Go, Cancel, /// A click on the backdrop.
    Outside }

/// A dialog: dimmed backdrop, rounded surface, title, `body`, then Cancel and the main button (text, tooltip, tone). Only the body
/// scrolls when the window is too short for it. Esc closes it (see `App::keys`).
fn modal(ctx: &egui::Context, check: &mut Check, key: &'static str, width: f32, title: &str, main: (&str, &str, Tone), body: impl FnOnce(&mut egui::Ui, &mut Check)) -> Answer {
    let dark = ctx.theme() == egui::Theme::Dark;
    let p = pal(dark);
    let id = egui::Id::unique(key);
    let opening = check.key != key;
    if opening {
        *check = Check { key, tried: false, focus: true };
        // Whatever had the focus is behind the backdrop now.
        if let Some(id) = ctx.memory(|m| m.focused()) { ctx.memory_mut(|m| m.surrender_focus(id)); }
    }
    let frame = egui::Frame::new().fill(p.surface).stroke(egui::Stroke::new(1.0, p.border)).corner_radius(14).inner_margin(egui::Margin { right: 12, ..egui::Margin::same(22) })
        .shadow(ctx.global_style().visuals.window_shadow);
    let r = egui::Modal::new(id)
        .area(egui::Modal::default_area(id).order(egui::Order::Middle))
        .frame(frame)
        .backdrop_color(Color32::from_black_alpha(if dark { 150 } else { 90 }))
        .show(ctx, |ui| {
            // The last 10 points of the width are for the scroll bar, so that it does not cover the fields.
            ui.set_width(width.min(ctx.content_rect().width() - 58.0) + 10.0);
            // An area offers its content only the size it had last frame, so without this a tall body never gets more room.
            ui.set_max_height(ctx.content_rect().height() - 70.0);
            ui.spacing_mut().item_spacing.y = 8.0;
            ui.label(semi(title, 17.0));
            ui.add_space(4.0);
            let scroll = egui::ScrollArea::vertical().max_height(ui.available_height() - 46.0).auto_shrink([false, true]).content_margin(egui::Margin { right: 10, ..Default::default() });
            (if opening { scroll.vertical_scroll_offset(0.0) } else { scroll }).show(ui, |ui| body(ui, check));
            dialog_buttons(ui, |ui| action(ui, main.0, main.1, main.2))
        });
    // Enter takes the focus off a one-line field; a multi-line field and a focused button keep it, and do something else with the key.
    // A held key does not count, nor the press that opened the dialog, nor any Enter for what cannot be undone: that takes the button.
    let enter = !opening && main.2 != Tone::DangerSolid && ctx.memory(|m| m.focused().is_none())
        && ctx.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Key { key: egui::Key::Enter, pressed: true, repeat: false, .. })));
    let (go, cancel) = r.inner;
    if cancel { Answer::Cancel } else if go || enter { Answer::Go } else if r.backdrop_response.clicked() { Answer::Outside } else { Answer::None }
}

/// An error in full: it wraps, and scrolls when it is long.
fn error_box(ui: &mut egui::Ui, text: &str) {
    // Inside another scroll area the height left can be 0, hence the minimum.
    egui::ScrollArea::vertical().id_salt("error").max_height(96.0).min_scrolled_height(96.0).auto_shrink([false, true])
        .show(ui, |ui| banner(ui, theme::pal_of(ui).danger, Icon::Warn, RichText::new(text), |_| {}));
}

/// A switch whose label can be clicked too; true when it was flipped.
fn switch_label(ui: &mut egui::Ui, on: &mut bool, label: &str) -> bool {
    let flipped = toggle(ui, on).changed();
    let by_label = ui.add(egui::Label::new(label).sense(egui::Sense::CLICK)).clicked();
    if by_label { *on = !*on; }
    flipped || by_label
}

/// The row of buttons that ends a dialog: Cancel, then the main one on its right.
fn dialog_buttons(ui: &mut egui::Ui, main: impl FnOnce(&mut egui::Ui) -> bool) -> (bool, bool) {
    let (mut go, mut cancel) = (false, false);
    ui.add_space(8.0);
    ui.horizontal(|ui| ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        ui.add_space(10.0); // see the scroll bar in `modal`
        go = main(ui);
        if action(ui, t("Cancel"), t("Close without doing anything"), Tone::Neutral) { cancel = true; }
    }));
    (go, cancel)
}

impl App {
    fn settings_page(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let p = pal(ctx.theme() == egui::Theme::Dark);
        let mut changed = false;
        let mut test = false;
        let mut repick = false;
        let mut refetch = false;
        let mut set_theme: Option<egui::ThemePreference> = None;
        let mut set_zoom: Option<f32> = None;

        section(ui, t("Appearance"), |ui| {
            let themes = [(t("System"), egui::ThemePreference::System), (t("Dark"), egui::ThemePreference::Dark), (t("Light"), egui::ThemePreference::Light)];
            let names: Vec<String> = themes.iter().map(|x| x.0.to_string()).collect();
            if let Some(i) = seg_row(ui, t("Theme"), "", &names, themes.iter().position(|x| x.1 == self.cfg.theme).unwrap_or(0)) { set_theme = Some(themes[i].1); }
            let zooms = [0.9_f32, 1.0, 1.1, 1.25, 1.5];
            let names: Vec<String> = zooms.iter().map(|z| format!("{}%", (z * 100.0).round())).collect();
            if let Some(i) = seg_row(ui, t("Interface size"), "", &names, zooms.iter().position(|z| (self.cfg.zoom - z).abs() < 0.01).unwrap_or(usize::MAX)) { set_zoom = Some(zooms[i]); }
            // Shown once there is a language besides English to pick.
            if !i18n::LANGS.is_empty() {
                let choices: Vec<(&str, &str)> = [("auto", t("Automatic")), ("en", "English")].into_iter().chain(i18n::LANGS.iter().map(|l| (l.0, l.1))).collect();
                let names: Vec<String> = choices.iter().map(|c| c.1.to_string()).collect();
                if let Some(i) = seg_row(ui, t("Language"), "", &names, choices.iter().position(|c| c.0 == self.cfg.lang).unwrap_or(usize::MAX)) {
                    self.cfg.lang = choices[i].0.into();
                    i18n::set(choices[i].0);
                    changed = true;
                }
            }
        });

        if cfg!(any(windows, target_os = "macos")) {
            section(ui, t("Startup"), |ui| {
                let mut on = self.login_on;
                let help = if cfg!(windows) { t("Adds Tender to the programs Windows starts when you sign in. Turn it off here to remove it.") } else { t("Adds a launch agent in your Library folder. Turn it off here to remove it.") };
                let mut flipped = false;
                setting_row(ui, t("Start Tender when I sign in"), help, 38.0, |ui| flipped = toggle(ui, &mut on).changed());
                if flipped {
                    match login::set(on) {
                        Ok(()) => { self.login_on = on; self.cfg.launch_at_login = on; changed = true; }
                        Err(e) => self.status = Some((false, e, Instant::now())),
                    }
                }
            });
        }

        section(ui, t("Updates"), |ui| {
            let steps = [(t("Off"), 0), ("1 s", 1), ("3 s", 3), ("5 s", 5), ("10 s", 10), ("30 s", 30)];
            let names: Vec<String> = steps.iter().map(|s| s.0.to_string()).collect();
            if let Some(i) = seg_row(ui, t("Refresh lists every"), t("How often the open page reloads while this window is focused. With Off, use the Refresh button."), &names, steps.iter().position(|s| s.1 == self.cfg.refresh).unwrap_or(usize::MAX)) {
                self.cfg.refresh = steps[i].1;
                changed = true;
            }
            let mut on = self.cfg.check_updates;
            let mut flipped = false;
            setting_row(ui, &tf!("Check for new versions of Tender and {engine} when the app starts", engine = engine().label()), t("Contacts github.com once per launch. Nothing about your machine or containers is sent."), 38.0, |ui| flipped = toggle(ui, &mut on).changed());
            if flipped {
                self.cfg.check_updates = on;
                changed = true;
                if !on { self.update = None; self.tender_update = None; }
            }
        });

        let label = engine().label();
        section(ui, &tf!("Container engine · {engine}", engine = label), |ui| {
            let engines = [(t("Auto"), "auto"), ("Podman", "podman"), ("Docker", "docker"), ("nerdctl", "nerdctl")];
            let names: Vec<String> = engines.iter().map(|e| e.0.to_string()).collect();
            let now = if self.detecting { t("Looking for a container engine… Auto uses the first of Podman, Docker and nerdctl that can reach its engine.").to_string() } else { tf!("Using {engine}. Auto uses the first of Podman, Docker and nerdctl that can reach its engine.", engine = label) };
            if let Some(i) = seg_row(ui, t("Engine"), &now, &names, engines.iter().position(|e| e.1 == self.cfg.engine).unwrap_or(0)) {
                // A path belongs to one engine, so an explicit switch drops it.
                self.cfg.engine = engines[i].1.into();
                self.cfg.path.clear();
                self.cfg.connection.clear(); // a context or connection belongs to one engine too
                self.path_edit.clear();
                (self.testing, self.tested) = (None, None);
                changed = true;
                repick = true;
            }
            let cli = engine().cli();
            let exe = if cfg!(windows) { format!("{cli}.exe") } else { cli.to_string() };
            let needs = match engine() {
                Engine::Podman => t("Tender only needs the Podman CLI. The Podman Desktop app is not required."),
                Engine::Docker => t("Tender only needs the Docker CLI and an engine to talk to (Docker Desktop, Colima, OrbStack or Rancher Desktop)."),
                Engine::Nerdctl => t("Tender needs nerdctl, or Finch (give the path to finch). Rancher Desktop in containerd mode and Lima provide nerdctl."),
            };
            let leave = if cfg!(windows) { tf!("Leave empty to find {cli} automatically, or give the full path to {exe}, or a command for a CLI inside WSL such as wsl -d Ubuntu -u root {cli}.", cli = cli, exe = exe) } else { tf!("Leave empty to find {cli} automatically, or give the full path to {exe}.", cli = cli, exe = exe) };
            setting_block(ui, t("Executable"), &format!("{needs} {leave}"), |ui| {
                ui.horizontal_wrapped(|ui| {
                    let w = (ui.available_width() - 170.0).clamp(120.0, 420.0);
                    let field = input(ui, &mut self.path_edit, &tf!("{cli}  (found automatically)", cli = cli), w);
                    if field.changed() { self.tested = None; }
                    let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if action(ui, t("Apply"), &tf!("Use this {cli} executable", cli = cli), Tone::Primary) || enter {
                        self.cfg.path = self.path_edit.trim().to_string();
                        changed = true;
                        repick = true;
                        test = true;
                    }
                    if action(ui, t("Test"), t("Run what is typed here with --version, without saving it"), Tone::Neutral) { test = true; }
                    if self.testing.is_some() { spin(ui); }
                });
                if let Some(r) = &self.tested {
                    ui.add_space(6.0);
                    let (text, color) = match r { Ok(v) => (tf!("It works: {version}", version = v), p.running), Err(e) => (e.clone(), p.danger) };
                    ui.label(RichText::new(text).size(12.5).color(color));
                }
            });
            if engine() != Engine::Nerdctl {
                setting_block(ui, t("Connection"), t("Every command Tender runs goes to this one. The engine's own default is never changed."), |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                        match &self.conns {
                            None => { spin(ui); ui.label(RichText::new(t("Loading…")).color(p.muted)); }
                            Some(Err(e)) => { ui.label(RichText::new(tf!("Could not list connections: {error}", error = e.lines().next().unwrap_or(""))).color(p.danger)); }
                            Some(Ok(list)) => {
                                if list.is_empty() && self.cfg.connection.is_empty() { ui.label(RichText::new(t("No connections found")).color(p.muted)); }
                                for c in list {
                                    // The engine's own default is stored as "" so no flag is passed at all.
                                    let on = if self.cfg.connection.is_empty() { c.default } else { c.name == self.cfg.connection };
                                    if chip_button(ui, &c.name, on) && !on {
                                        self.cfg.connection = if c.default { String::new() } else { c.name.clone() };
                                        self.cfg.conn_engine = engine().cli().into();
                                        changed = true;
                                        repick = true;
                                    }
                                }
                                // A stored name the engine no longer lists stays selected, so Tender never quietly moves to another host.
                                if !self.cfg.connection.is_empty() && !list.iter().any(|c| c.name == self.cfg.connection) {
                                    chip_button(ui, &tf!("{name} (missing)", name = self.cfg.connection), true);
                                }
                            }
                        }
                        if icon_button(ui, Icon::Refresh, t("Reload the list"), true) { refetch = true; }
                    });
                });
            }
        });

        section(ui, t("About"), |ui| {
            setting_row(ui, &format!("Tender {}", env!("CARGO_PKG_VERSION")), t("A small native front end for the Podman, Docker and nerdctl CLIs."), 150.0, |ui| {
                if action(ui, t("Reset to defaults"), t("Restore every setting"), Tone::Danger) {
                    let ask = t("Reset every setting? The theme, the interface size and the refresh interval go back to their defaults. The engine goes back to Auto, without a path or a connection. The update check is turned on. Tender no longer starts when you sign in.");
                    self.confirm = Some((ask.into(), vec![RESET.into()], String::new(), t("Reset").into()));
                }
            });
            if let Some(path) = Settings::path() {
                setting_block(ui, "", &tf!("Settings file: {path}", path = path.display()), |_| {});
            }
        });

        if let Some(p) = set_theme { self.cfg.theme = p; apply_theme(&ctx, p); changed = true; }
        if let Some(z) = set_zoom { self.cfg.zoom = z; ctx.set_zoom_factor(z); changed = true; }
        if changed { self.cfg.save(); }
        if repick { self.pick_engine(&ctx); }
        if refetch { self.fetch_conns(&ctx); }
        if test {
            let (id, path) = (self.next(), self.path_edit.trim().to_string());
            (self.testing, self.tested) = (Some((id, path.clone())), None);
            let tx = self.tx.clone();
            std::thread::spawn(move || {
                let _ = tx.send(Msg::Tested(id, podman::test_cli(&path)));
                ctx.request_repaint();
            });
        }
    }

    fn reset_settings(&mut self, ctx: &egui::Context) {
        let failed = if self.login_on { login::set(false).err() } else { None };
        self.login_on &= failed.is_some();
        self.cfg = Settings { launch_at_login: self.login_on, ..Settings::default() };
        i18n::set(&self.cfg.lang);
        self.path_edit.clear();
        (self.testing, self.tested) = (None, None);
        apply_theme(ctx, self.cfg.theme);
        ctx.set_zoom_factor(self.cfg.zoom);
        self.cfg.save();
        self.pick_engine(ctx);
        // After pick_engine, which clears the status.
        if let Some(e) = failed { self.status = Some((false, e, Instant::now())); }
    }
}

impl App {
    fn dialogs(&mut self, ctx: &egui::Context) {
        let p = pal(ctx.theme() == egui::Theme::Dark);
        let mut exec: Option<(Vec<String>, String)> = None;
        let mut view: Option<(String, Option<String>, Vec<String>)> = None;

        if let Some((msg, args, done, verb)) = self.confirm.clone() {
            match modal(ctx, &mut self.check, "confirm", 400.0, t("Are you sure?"), (&verb, t("Confirm"), Tone::DangerSolid), |ui, _| { ui.label(&msg); }) {
                Answer::None => {}
                Answer::Go => { exec = Some((args, done)); self.confirm = None; }
                Answer::Cancel | Answer::Outside => self.confirm = None,
            }
        }

        if let Some(f) = self.rename.as_mut() {
            let answer = modal(ctx, &mut self.check, "rename", 400.0, t("Rename container"), (t("Rename"), t("Rename the container"), Tone::Primary), |ui, _| {
                let field = crate::widgets::field(ui, t("Name"), &mut f.text, "");
                if std::mem::take(&mut f.focus) { field.request_focus(); }
                if f.tried && let Some(m) = rename_problem(&f.old, &f.text) { ui.label(RichText::new(m).size(12.0).color(p.danger)); }
            });
            let mut close = matches!(answer, Answer::Cancel | Answer::Outside);
            if answer == Answer::Go {
                (f.tried, f.focus) = (true, true);
                if rename_problem(&f.old, &f.text).is_none() {
                    let new = f.text.trim().to_string();
                    exec = Some((vec!["rename".into(), f.id.clone(), new.clone()], tf!("Renamed {old} to {new}", old = f.old, new = new)));
                    close = true;
                }
            }
            if close { self.rename = None; }
        }

        let mut pull: Option<String> = None;
        if let Some((kind, text)) = self.ask.as_mut() {
            let (title, label, hint, key, main) = match kind {
                Ask::Pull => (t("Pull image"), t("Image"), "docker.io/library/nginx:latest", "ask-pull", (t("Pull"), t("Download the image"), Tone::Primary)),
                Ask::Volume => (t("New volume"), t("Name"), "my-data", "ask-volume", (t("Create"), t("Create the volume"), Tone::Primary)),
                Ask::Network => (t("New network"), t("Name"), "my-network", "ask-network", (t("Create"), t("Create the network"), Tone::Primary)),
            };
            let problem = |text: &str| if *kind == Ask::Pull { image_problem(text) } else { rename_problem("", text) };
            let answer = modal(ctx, &mut self.check, key, 420.0, title, main, |ui, check| {
                let r = crate::widgets::field(ui, label, text, hint);
                check.field(ui, &r, problem(text));
            });
            let mut close = matches!(answer, Answer::Cancel | Answer::Outside);
            if answer == Answer::Go {
                if problem(text).is_some() { self.check.fail(ctx); } else {
                    let t = text.trim().to_string();
                    match kind {
                        Ask::Pull => pull = Some(t),
                        Ask::Volume => exec = Some((vec!["volume".into(), "create".into(), t.clone()], tf!("Created volume {name}", name = t))),
                        Ask::Network => exec = Some((vec!["network".into(), "create".into(), t.clone()], tf!("Created network {name}", name = t))),
                    }
                    close = true;
                }
            }
            if close { self.ask = None; }
        }

        // The two forms keep what was typed when the backdrop is clicked by accident: only Cancel and Esc close them.
        if let Some((m, _)) = self.machine.as_mut() {
            let answer = modal(ctx, &mut self.check, "new-machine", 440.0, t("New machine"), (t("Create"), t("Create the machine"), Tone::Primary), |ui, check| {
                let r = crate::widgets::field(ui, t("Name"), &mut m.name, "podman-machine-dev");
                // The ranges below are inside what machine_init_args accepts, so only the name can be wrong.
                check.field(ui, &r, podman::machine_init_args(m).err().as_deref());
                ui.columns(3, |c| {
                    num_field(&mut c[0], t("CPUs"), &mut m.cpus, 1..=256, 0.1);
                    num_field(&mut c[1], t("Memory (MB)"), &mut m.mem_mb, 512..=1_048_576, 64.0);
                    num_field(&mut c[2], t("Disk (GB)"), &mut m.disk_gb, 1..=16_384, 1.0);
                });
                ui.add_space(4.0);
                for (on, text) in [(&mut m.rootful, t("Rootful (can use ports below 1024)")), (&mut m.start, t("Start it after creating"))] {
                    ui.horizontal(|ui| {
                        check_box(ui, on);
                        if ui.add(egui::Label::new(text).sense(egui::Sense::CLICK)).clicked() { *on = !*on; }
                    });
                }
                let note = if cfg!(windows) { format!("{}\n{}", t("Creating downloads the machine image the first time and can take minutes."), t("On WSL only one machine runs at a time, so starting this one stops the others.")) } else { t("Creating downloads the machine image the first time and can take minutes.").to_string() };
                ui.label(RichText::new(note).size(12.0).color(p.muted));
            });
            let mut close = answer == Answer::Cancel;
            if answer == Answer::Go {
                match podman::machine_init_args(m) {
                    Ok(a) => { exec = Some((a, tf!("Created machine {name}", name = m.name.trim()))); close = true; }
                    Err(_) => self.check.fail(ctx),
                }
            }
            if close { self.machine = None; }
        }

        let mut run: Option<RunForm> = None;
        // A failed run brings its form back whenever it fails: it waits until any other dialog is closed.
        if self.confirm.is_none() && self.rename.is_none() && self.ask.is_none() && self.machine.is_none() && let Some(f) = self.run.as_mut() {
            if self.check.key != "run" { f.more |= f.restart > 0 || !(f.network.trim().is_empty() && f.command.trim().is_empty()); }
            let answer = modal(ctx, &mut self.check, "run", 460.0, t("Run a container"), (t("Run"), t("Start the container"), Tone::Primary), |ui, check| run_fields(ui, check, f));
            if answer == Answer::Go {
                let problems = run_problems(f);
                if problems.iter().all(Option::is_none) { run = Some(RunForm { error: String::new(), ..f.clone() }); }
                else { f.more |= problems[5..].iter().any(Option::is_some); self.check.fail(ctx); }
            }
            if answer == Answer::Cancel || run.is_some() { self.run = None; }
        }
        if self.confirm.is_none() && self.rename.is_none() && self.ask.is_none() && self.machine.is_none() && self.run.is_none() { self.check.key = ""; }

        if let Some(v) = self.viewer.as_mut() {
            let mut open = true;
            let mut reload = false;
            let mut changed = false;
            let mut to_end = false;
            let room = ctx.content_rect().shrink(12.0);
            egui::Window::new(v.title.clone()).id(egui::Id::unique("viewer")).open(&mut open).collapsible(false)
                .default_rect(egui::Rect::from_center_size(room.center(), egui::vec2(800.0, 520.0).min(room.size()))).max_size(room.size()).constrain_to(room).show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    if v.logs_of.is_some() {
                        if icon_button(ui, Icon::Refresh, t("Reload the logs"), true) { reload = true; }
                        to_end = switch_label(ui, &mut v.follow, t("Follow")) && v.follow;
                        ui.add_space(8.0);
                        changed |= switch_label(ui, &mut v.stamps, t("Timestamps"));
                    }
                    let copied = v.copied.is_some_and(|at| at.elapsed() < Duration::from_millis(1500));
                    if icon_button(ui, if copied { Icon::Check } else { Icon::Copy }, t("Copy what is shown to the clipboard"), true) {
                        ui.ctx().copy_text(v.shown.text.clone());
                        v.copied = Some(Instant::now());
                        ui.ctx().request_repaint_after(Duration::from_millis(1550));
                    }
                    changed |= search_box(ui, &mut v.find, egui::Id::unique("viewer-find"), t("Search…"), 180.0, p.bg).changed();
                    if copied { ui.label(RichText::new(t("Copied")).color(p.running)); }
                    else if !v.find.is_empty() { ui.label(RichText::new(match_label(v.hits)).color(p.muted)); }
                    else if v.follow && !v.bottom { ui.label(RichText::new(t("Paused while scrolled up")).color(p.muted)); }
                });
                if !v.error.is_empty() { error_box(ui, &v.error); }
                if v.logs_of.is_some() && v.lines >= v.asked {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(tf!("Only the last {n} lines are shown.", n = v.asked)).size(12.0).color(p.muted));
                        let all = podman::LOG_TAILS[1];
                        if v.asked < all && ui.link(RichText::new(t("Load more")).size(12.0)).on_hover_text(tf!("Show the last {n} lines", n = all)).clicked() { v.tail = all; }
                    });
                }
                egui::Frame::new().fill(p.code).stroke(egui::Stroke::new(1.0, p.border)).corner_radius(8).inner_margin(egui::Margin::same(10)).show(ui, |ui| {
                    let out = egui::ScrollArea::both().id_salt(v.opened).stick_to_bottom(v.logs_of.is_some()).auto_shrink(false).show(ui, |ui| {
                        if !v.text.trim().is_empty() { ui.add(egui::Label::new(v.shown.clone()).selectable(true)); }
                        else if v.loading { ui.horizontal(|ui| { spin(ui); ui.label(t("Loading…")); }); }
                        else if v.error.is_empty() { ui.label(RichText::new(t("(no output)")).color(p.muted)); }
                        if to_end { ui.scroll_to_cursor(Some(egui::Align::BOTTOM)); }
                    });
                    v.bottom = out.state.clamped_offset().y + out.inner_rect.height() >= out.content_size.y - 2.0;
                });
            });
            if changed { v.update(); }
            // Only while someone can see it: this also runs with the window hidden in the tray.
            if v.follow && v.bottom && ctx.input(|i| i.viewport().focused.unwrap_or(true)) && v.last.elapsed() >= Duration::from_secs(2) { reload = true; }
            if (reload || v.tail != v.asked) && !v.loading && let Some(id) = v.logs_of.clone() { view = Some((v.title.clone(), Some(id.clone()), vec!["logs".into(), id])); }
            if !open { self.viewer = None; }
        }

        if let Some(image) = pull { self.pull(ctx, image); }
        if let Some(f) = run {
            let (args, done) = (run_args(&f), tf!("Started a container from {image}", image = f.image.trim()));
            self.run_container(ctx, f, args, done);
        }
        if let Some((a, done)) = exec {
            match a.first().map(String::as_str) { None => self.stop_wsl(ctx), Some(RESET) => self.reset_settings(ctx), Some(_) => self.exec(ctx, a, done) }
        }
        if let Some((t, l, a)) = view { self.view(ctx, t, l, a); }
    }
}

/// The restart policies: label, and value of `--restart`. The first one is what the engine does when nothing is passed.
fn restart_policies() -> [(&'static str, &'static str); 4] {
    [(t("No"), ""), (t("Always"), "always"), (t("Unless stopped"), "unless-stopped"), (t("On failure"), "on-failure")]
}

/// The body of the Run form.
fn run_fields(ui: &mut egui::Ui, check: &mut Check, f: &mut RunForm) {
    let p = theme::pal_of(ui);
    if !f.error.is_empty() { error_box(ui, &f.error); }
    let [image, name, ports, env, volume, network, command] = run_problems(f);
    let r = field(ui, t("Image"), &mut f.image, "nginx:latest");
    check.field(ui, &r, image.as_deref());
    ui.columns(2, |c| {
        let r = field(&mut c[0], t("Name (optional)"), &mut f.name, "my-nginx");
        check.field(&mut c[0], &r, name.as_deref());
        let r = field(&mut c[1], t("Ports (optional)"), &mut f.ports, "8080:80, 5432:5432");
        check.field(&mut c[1], &r, ports.as_deref());
    });
    let r = field_lines(ui, t("Environment (optional, one per line)"), &mut f.env, "KEY=value\nOTHER=1", 3);
    check.field(ui, &r, env.as_deref());
    let folder = if cfg!(windows) { r"C:\site:/usr/share/nginx/html" } else { "/Users/me/site:/usr/share/nginx/html" };
    let r = field_lines(ui, t("Volumes (optional, one per line)"), &mut f.volume, &format!("my-data:/data\n{folder}"), 3);
    check.field(ui, &r, volume.as_deref());

    let (rect, r) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 26.0), egui::Sense::click());
    if r.clicked() { f.more = !f.more; }
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, t("More options")));
    icons::chevron(ui.painter(), egui::pos2(rect.left() + 7.0, rect.center().y), 13.0, ui.ctx().animate_bool_with_time(r.id, f.more, 0.12), p.muted);
    ui.painter().text(egui::pos2(rect.left() + 20.0, rect.center().y), egui::Align2::LEFT_CENTER, t("More options"), strong(13.0), if r.hovered() { p.text } else { p.muted });
    focus_ring(ui, &r, 6.0);
    let opened = r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && f.more;
    if f.more {
        ui.label(semi(t("Restart policy"), 12.5).color(p.muted));
        let names = restart_policies().map(|x| (x.0.to_string(), None));
        if let Some(i) = segmented(ui, "restart", &names, f.restart) { f.restart = i; }
        let r = field(ui, t("Network"), &mut f.network, "my-network");
        check.field(ui, &r, network.as_deref());
        let r = field(ui, t("Command"), &mut f.command, "nginx -g \"daemon off;\"");
        check.field(ui, &r, command.as_deref());
        if opened { ui.scroll_to_cursor(Some(egui::Align::BOTTOM)); }
    }
}

/// Only what can never be an image reference; the engine judges the rest.
fn image_problem(image: &str) -> Option<&'static str> {
    let image = image.trim();
    if image.is_empty() { Some(t("Enter an image, for example nginx:latest")) }
    else if image.contains(char::is_whitespace) { Some(t("An image has no spaces in it, for example nginx:latest")) }
    else if image.starts_with('-') { Some(t("An image cannot start with -")) }
    else { None }
}

fn port_items(ports: &str) -> impl Iterator<Item = &str> { ports.split(|c: char| c == ',' || c.is_whitespace()).filter(|x| !x.is_empty()) }

fn line_items(lines: &str) -> impl Iterator<Item = &str> { lines.lines().map(str::trim).filter(|l| !l.is_empty()) }

/// `[ip:]host:container[-range][/proto]`, or a container port alone.
fn port_ok(item: &str) -> bool {
    let range = |r: &str| {
        let (a, b) = r.split_once('-').unwrap_or((r, r));
        matches!((a.parse::<u16>(), b.parse::<u16>()), (Ok(a), Ok(b)) if a <= b) && !r.contains('+') // "+80" parses as a number
    };
    let ip = |ip: &str| match ip.strip_prefix('[').and_then(|x| x.strip_suffix(']')) { Some(v6) => v6.parse::<std::net::Ipv6Addr>().is_ok(), None => ip.parse::<std::net::Ipv4Addr>().is_ok() };
    let (ports, proto) = item.split_once('/').unwrap_or((item, "tcp"));
    let (host, inside) = ports.rsplit_once(':').map_or((None, ports), |(h, c)| (Some(h), c));
    matches!(proto, "tcp" | "udp" | "sctp") && range(inside) && host.is_none_or(|h| match h.rsplit_once(':') {
        Some((addr, port)) => ip(addr) && (port.is_empty() || range(port)), // 127.0.0.1::80 is a free port of the host
        None => range(h),
    })
}

fn volume_ok(v: &str) -> bool {
    // C:\data:/data: the colon after a drive letter separates nothing.
    let drive = matches!(v.as_bytes(), [d, b':', b'\\' | b'/', ..] if d.is_ascii_alphabetic());
    !v.starts_with('-') && v[if drive { 2 } else { 0 }..].split_once(':').is_some_and(|(from, to)| !from.is_empty() && !to.is_empty())
}

/// Splits a command like a shell does: blanks separate words, quotes keep them together, \ takes a quote, a blank or a \ literally.
/// No variables or operators. None when a quote is not closed.
fn split_words(line: &str) -> Option<Vec<String>> {
    let (mut words, mut word, mut quote) = (vec![], None::<String>, None);
    let mut it = line.chars().peekable();
    while let Some(c) = it.next() {
        let escapes = match quote { None => "\"'\\ ", Some('"') => "\"\\", _ => "" };
        if quote == Some(c) { quote = None; }
        else if quote.is_none() && matches!(c, '"' | '\'') { quote = Some(c); word.get_or_insert_default(); }
        else if quote.is_none() && c.is_whitespace() { words.extend(word.take()); }
        else if c == '\\' && let Some(n) = it.next_if(|n| escapes.contains(*n)) { word.get_or_insert_default().push(n); }
        else { word.get_or_insert_default().push(c); }
    }
    words.extend(word);
    quote.is_none().then_some(words)
}

/// What is wrong with each field of the Run form: image, name, ports, env, volume, network, command (the last two are under More options).
fn run_problems(f: &RunForm) -> [Option<String>; 7] {
    let short = |x: &str| if x.chars().count() > 40 { x.chars().take(40).chain(['…']).collect() } else { x.to_string() };
    let env_ok = |e: &str| { let k = e.split('=').next().unwrap_or(""); !k.is_empty() && !k.starts_with('-') && !k.contains(char::is_whitespace) };
    let network = f.network.trim();
    [
        image_problem(&f.image).map(Into::into),
        if f.name.trim().is_empty() { None } else { rename_problem("", &f.name).map(Into::into) },
        port_items(&f.ports).find(|x| !port_ok(x)).map(|x| tf!("{entry} is not a port. Type 8080:80, 127.0.0.1:8080:80 or 53:53/udp", entry = short(x))),
        line_items(&f.env).find(|x| !env_ok(x)).map(|x| tf!("{entry} is not a variable. Type KEY=value, without spaces around the =", entry = short(x))),
        line_items(&f.volume).find(|x| !volume_ok(x)).map(|x| tf!("{entry} is not a volume. Type name:/path or folder:/path", entry = short(x))),
        (network.starts_with('-') || network.contains(char::is_whitespace)).then(|| t("Type the name of one network, for example my-network").into()),
        split_words(&f.command).is_none().then(|| t("A quote is not closed").into()),
    ]
}

/// The command a form without problems stands for.
fn run_args(f: &RunForm) -> Vec<String> {
    let one = |flag: &str, v: &str| if v.is_empty() { vec![] } else { vec![flag.to_string(), v.to_string()] };
    let mut a: Vec<String> = vec!["run".into(), "-d".into()];
    a.extend(one("--name", f.name.trim()));
    a.extend(port_items(&f.ports).flat_map(|x| one("-p", x)));
    a.extend(line_items(&f.env).flat_map(|x| one("-e", x)));
    a.extend(line_items(&f.volume).flat_map(|x| one("-v", x)));
    a.extend(one("--network", f.network.trim()));
    a.extend(one("--restart", restart_policies()[f.restart].1));
    a.push(f.image.trim().into());
    a.extend(split_words(&f.command).unwrap_or_default());
    a
}

/// "1 match" / "3 matches" next to the log search box.
fn match_label(n: usize) -> String { if n == 1 { t("1 match").into() } else { tf!("{n} matches", n = n) } }

/// One Tender at a time per user: the first holds this local port, a later launch asks it to show its window and quits.
/// All users of a machine share its ports, so each name gets its own.
/// shortcut: one pair of names in a thousand shares a port, use a lock file in the settings folder if that ever happens.
fn instance_port(user: &str) -> u16 { 47_291 + user.bytes().fold(0u16, |h, b| h.wrapping_mul(31).wrapping_add(b.into())) % 1000 }
fn user_name() -> String { std::env::var(if cfg!(windows) { "USERNAME" } else { "USER" }).unwrap_or_default() }
const INSTANCE_HELLO: &[u8] = b"tender";

/// True when a running Tender answered on this user's port (it then shows its window).
fn other_instance_answers() -> bool {
    use std::io::Read;
    let Ok(mut s) = std::net::TcpStream::connect_timeout(&(std::net::Ipv4Addr::LOCALHOST, instance_port(&user_name())).into(), Duration::from_secs(2)) else { return false };
    let _ = s.set_read_timeout(Some(Duration::from_secs(2)));
    let mut buf = [0; INSTANCE_HELLO.len()];
    s.read_exact(&mut buf).is_ok() && buf == INSTANCE_HELLO
}

fn main() -> eframe::Result {
    let instance = match std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, instance_port(&user_name()))) {
        Ok(l) => Some(l),
        Err(_) if other_instance_answers() => return Ok(()),
        Err(_) => None, // shortcut: some other program holds the port, so run without the guard
    };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Tender")
            .with_inner_size([1100.0, 700.0])
            .with_min_inner_size([760.0, 480.0])
            // Without this, eframe shows its own logo in the title bar and taskbar.
            .with_icon(std::sync::Arc::new(egui::IconData { rgba: tray::icon_rgba(64), width: 64, height: 64 })),
        ..Default::default()
    };
    eframe::run_native("Tender", options, Box::new(move |cc| Ok(Box::new(App::new(cc, instance)))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_theme_from_old_and_new_files() {
        use egui::ThemePreference::{Dark, Light, System};
        let theme = |j: &str| Settings::from_json(&serde_json::from_str(j).unwrap()).theme;
        assert_eq!((theme(r#"{"dark":true}"#), theme(r#"{"dark":false}"#)), (Dark, Light)); // old format
        assert_eq!((theme(r#"{"theme":"system"}"#), theme(r#"{"theme":"dark"}"#), theme(r#"{"theme":"light"}"#)), (System, Dark, Light));
        assert_eq!(theme(r#"{"theme":"light","dark":true}"#), Light); // the new key wins
        assert_eq!((theme("{}"), theme("null"), theme(r#"{"theme":7,"dark":"yes"}"#), theme(r#"{"theme":"blue"}"#)), (System, System, System, System));
        assert_eq!(theme(r#"{"theme":"blue","dark":false}"#), Light);
        for p in [System, Dark, Light] { assert_eq!(theme(&format!(r#"{{"theme":"{}"}}"#, theme_name(p))), p); }
    }

    #[test]
    fn settings_connection_defaults_to_the_engines_own() {
        let conn = |j: &str| Settings::from_json(&serde_json::from_str(j).unwrap()).connection;
        assert_eq!((conn(r#"{"connection":"work"}"#), conn("{}"), conn("null"), conn(r#"{"connection":7}"#)), ("work".into(), "".into(), "".into(), "".into()));
    }

    #[test]
    fn settings_launch_at_login_is_off_unless_saved_on() {
        let on = |j: &str| Settings::from_json(&serde_json::from_str(j).unwrap()).launch_at_login;
        assert_eq!((on(r#"{"launch_at_login":true}"#), on("{}"), on("null"), on(r#"{"launch_at_login":"yes"}"#), on(r#"{"launch_at_login":false}"#)), (true, false, false, false, false));
    }

    #[test]
    fn settings_survive_a_round_trip_and_a_damaged_file_is_kept() {
        let dir = std::env::temp_dir().join(format!("tender-settings-test-{}", std::process::id()));
        let file = dir.join("Tender").join("settings.json");
        assert!(Settings::load_from(&file).1.is_none(), "a first start is not damage");
        let set = Settings { refresh: 10, zoom: 1.25, path: r"C:\a b\docker.exe".into(), check_updates: false, ..Default::default() };
        set.save_to(&file).unwrap();
        set.save_to(&file).unwrap(); // over an existing file
        let (got, note) = Settings::load_from(&file);
        assert_eq!((got.refresh, got.zoom, got.path, got.check_updates, note), (10, 1.25, set.path, false, None));
        std::fs::write(&file, b"{\"refresh\":10,\"zo").unwrap();
        let (got, note) = Settings::load_from(&file);
        assert_eq!(got.refresh, Settings::default().refresh);
        assert!(note.is_some_and(|n| n.contains("settings.json.bad")));
        assert_eq!(std::fs::read(file.with_extension("json.bad")).unwrap(), b"{\"refresh\":10,\"zo");
        assert!(Settings::default().save_to(&file.join("below a file")).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }

    fn held(tab: Tab, args: &[&str], ended: Option<u64>) -> Held { Held { id: 0, tab, args: args.iter().map(|a| a.to_string()).collect(), hide: vec![], form: None, ended } }

    #[test]
    fn rows_are_released_by_the_first_list_requested_after_the_command() {
        let mut h = vec![held(Tab::Containers, &["stop", "a"], None), held(Tab::Containers, &["rm", "b"], Some(5)), held(Tab::Volumes, &["volume", "rm", "c"], Some(5))];
        let left = |h: &[Held]| h.iter().map(|h| h.args.last().unwrap().clone()).collect::<String>();
        release(&mut h, Tab::Containers, 5); // requested before the rm ended: still has b
        assert_eq!(left(&h), "abc");
        release(&mut h, Tab::Images, 6);
        assert_eq!(left(&h), "abc");
        release(&mut h, Tab::Containers, 6);
        assert_eq!(left(&h), "ac", "the stop still runs, c is on another tab");
    }

    #[test]
    fn a_second_click_sends_only_what_is_not_running_yet() {
        let run = |h: &[Held], a: &[&str]| not_yet_running(h, a.iter().map(|x| x.to_string()).collect()).join(" ");
        let h = [held(Tab::Containers, &["stop", "a", "b"], None), held(Tab::Images, &["image", "prune", "-f"], None), held(Tab::Volumes, &["volume", "create", "x"], Some(3))];
        assert_eq!((run(&h, &["stop", "a"]), run(&h, &["stop", "b", "c"]), run(&h, &["start", "a"])), ("".into(), "stop c".into(), "start a".into()));
        assert_eq!((run(&h, &["image", "prune", "-f"]), run(&h, &["volume", "prune", "-a", "-f"])), ("".into(), "volume prune -a -f".into()));
        assert_eq!(run(&h, &["volume", "create", "x"]), "volume create x", "it ended, so it may fail again with its own message");
    }

    /// `no_answer` compares with the wording of podman.rs.
    #[test]
    fn an_answer_that_did_not_come_is_told_from_an_engine_that_is_down() {
        let _t = podman::fake_engine::TURN.lock().unwrap_or_else(|p| p.into_inner()); // the engine is process-wide
        let src = include_str!("podman.rs");
        for text in ["{cli} did not answer within {secs} s", "bad JSON from {cli}: {error}"] { assert!(src.contains(text), "{text}"); }
        let cli = engine().cli();
        assert!(no_answer(&format!("{cli} did not answer within 30 s")) && no_answer(&format!("bad JSON from {cli}: EOF")));
        assert!(!no_answer("Cannot connect to the Docker daemon. Is the docker daemon running?") && !no_answer(&podman::not_found_prefix()));
    }

    #[test]
    fn each_user_has_an_own_instance_port() {
        let ports: Vec<u16> = ["", "denis", "Denis", "a much longer user name than most"].map(instance_port).into();
        assert!(ports.iter().all(|p| (47_291..48_291).contains(p)));
        assert_ne!(ports[1], ports[2]);
    }

    #[test]
    fn run_form_becomes_arguments() {
        let f = RunForm { image: " nginx:1.27 ".into(), ..Default::default() };
        assert_eq!(run_args(&f), ["run", "-d", "nginx:1.27"]);
        let f = RunForm {
            image: "nginx".into(), name: " web ".into(), ports: "8080:80, 53:53/udp  443".into(),
            env: "A=1, 2\n\n  B=x y=z  \nHOME\r\n".into(), volume: "C:\\data:/data\nvol:/v:ro".into(),
            network: " back ".into(), restart: 2, command: "nginx -g \"daemon off;\"".into(), ..Default::default()
        };
        assert!(run_problems(&f).iter().all(Option::is_none));
        assert_eq!(run_args(&f), ["run", "-d", "--name", "web", "-p", "8080:80", "-p", "53:53/udp", "-p", "443", "-e", "A=1, 2", "-e", "B=x y=z", "-e", "HOME",
            "-v", "C:\\data:/data", "-v", "vol:/v:ro", "--network", "back", "--restart", "unless-stopped", "nginx", "nginx", "-g", "daemon off;"]);
    }

    #[test]
    fn run_form_problems_sit_at_their_field() {
        let f = RunForm { image: "--rm".into(), name: "-x".into(), ports: "80:x".into(), env: "A B=1".into(), volume: "/data".into(), network: "a b".into(), command: "sh -c 'x".into(), ..Default::default() };
        assert!(run_problems(&f).iter().all(Option::is_some));
        let bad: Vec<bool> = run_problems(&RunForm { env: "=1".into(), ..Default::default() }).iter().map(Option::is_some).collect();
        assert_eq!(bad, [true, false, false, true, false, false, false]); // the empty image and the variable without a name
    }

    #[test]
    fn ports_and_volumes_are_checked() {
        for ok in ["80", "8080:80", "127.0.0.1:8080:80", "127.0.0.1::80", "[::1]:8080:80", "53:53/udp", "9000-9010:9000-9010/tcp", "3000-3005"] { assert!(port_ok(ok), "{ok}"); }
        for bad in ["", ":", "80:", ":80", "x", "+80", "99999", "80:80/http", "10-5", "localhost:80:80", "::1:80:80", "1:2:3", "-p"] { assert!(!port_ok(bad), "{bad}"); }
        for ok in ["vol:/data", "/srv/x:/data:ro", r"C:\data:/data", "c:/data:/data", r".\site:/data"] { assert!(volume_ok(ok), "{ok}"); }
        for bad in ["vol", "/data", r"C:\data", "c:/data", "vol:", ":/data", "-v:/x"] { assert!(!volume_ok(bad), "{bad}"); }
    }

    #[test]
    fn command_splits_like_a_shell() {
        let words = |s: &str| split_words(s).map(|w| w.join("|"));
        assert_eq!(words("  sleep   60 "), Some("sleep|60".into()));
        assert_eq!(words(r#"sh -c "echo 'a b' \"c\"" x'y z'"#), Some(r#"sh|-c|echo 'a b' "c"|xy z"#.into()));
        assert_eq!(words(r#"printf 'a\n' "" b\ c C:\tmp"#), Some(r"printf|a\n||b c|C:\tmp".into()));
        assert_eq!((words(""), words("a 'b")), (Some("".into()), None));
    }

    #[test]
    fn log_window_filters_and_marks() {
        let mut v = Viewer::new("t".into(), "one Error\ntwo\nerror ERROR İerror".into(), None);
        assert_eq!((v.lines, v.shown.text.as_str()), (3, "one Error\ntwo\nerror ERROR İerror"));
        v.find = "ERROR".into();
        v.update();
        assert_eq!((v.hits, v.shown.text.as_str()), (2, "one Error\nerror ERROR İerror"));
        assert_eq!(v.shown.sections.iter().filter(|s| s.format.background != Color32::TRANSPARENT).count(), 1); // İ grows in lowercase: no marks on that line
    }

    #[test]
    fn match_counts_read_naturally() {
        assert_eq!((match_label(0), match_label(1), match_label(3)), ("0 matches".into(), "1 match".into(), "3 matches".into()));
    }
}
