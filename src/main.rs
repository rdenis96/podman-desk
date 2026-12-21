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

    fn load() -> Self {
        let v: Value = Self::path()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or(Value::Null);
        Self::from_json(&v)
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
        if let Some(p) = Self::path() {
            let _ = std::fs::create_dir_all(p.parent().unwrap());
            let _ = std::fs::write(p, serde_json::json!({ "theme": theme_name(self.theme), "refresh": self.refresh, "zoom": self.zoom, "engine": self.engine, "path": self.path, "check_updates": self.check_updates, "lang": self.lang, "connection": self.connection, "conn_engine": self.conn_engine, "launch_at_login": self.launch_at_login }).to_string());
        }
    }
}

fn theme_name(p: egui::ThemePreference) -> &'static str {
    match p { egui::ThemePreference::System => "system", egui::ThemePreference::Dark => "dark", egui::ThemePreference::Light => "light" }
}

/// How long a quit or an engine switch waits for each pending remove.
const FLUSH_SECS: u64 = 10;

const TABS: [Tab; 7] = [Tab::Containers, Tab::Images, Tab::Volumes, Tab::Networks, Tab::Pods, Tab::Machines, Tab::System];

fn tab_name(tab: Tab) -> &'static str {
    match tab {
        Tab::Containers => t("Containers"), Tab::Images => t("Images"), Tab::Volumes => t("Volumes"), Tab::Networks => t("Networks"),
        Tab::Pods => t("Pods"), Tab::Machines => t("Machines"), Tab::System => t("System"), Tab::Settings => t("Settings"),
    }
}

enum Msg {
    /// Generation (see `App::generation`), tab, result, and whether more for this fetch follows (volume sizes).
    Data(u64, Tab, Result<Value, String>, bool),
    Stats(u64, Result<Vec<Stat>, String>),
    /// Generation, and the engine's update check.
    Update(u64, Result<podman::Update, String>),
    Upgrading(String),
    Upgraded(Result<String, String>),
    /// A newer Tender, and the result of installing it (on Ok, Tender quits so the new one can start).
    TenderUpdate(Result<podman::Update, String>),
    TenderInstalled(Result<(), String>),
    /// The result, and the hide-keys of a remove that ran (see `App::settling`); empty for everything else.
    Done(Result<String, String>, Vec<String>),
    Text(String, Result<String, String>),
    /// Generation, Auto's pick, and the WSL command line when that is what reached an engine.
    Engine(u64, Engine, Option<String>),
    /// The engine they were listed for, and the list.
    Conns(Engine, Result<Vec<podman::Conn>, String>),
    WslStopped(Result<String, String>),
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
    Logs(String),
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
struct Pending { keys: Vec<String>, args: Vec<String>, done: String, due: Instant }

#[derive(Clone, Copy, PartialEq)]
enum Ask { Pull, Volume, Network }

struct RenameForm { id: String, old: String, text: String, /// Focus the field once, when the window opens.
    focus: bool, /// Rename was pressed once: from then on the problem, if any, is shown.
    tried: bool }

struct Viewer { title: String, text: String, logs_of: Option<String>, follow: bool, find: String, last: Instant, loading: bool }

impl Viewer {
    fn new(title: String, text: String, logs_of: Option<String>) -> Self {
        Self { title, text, logs_of, follow: false, find: String::new(), last: Instant::now(), loading: false }
    }
}

#[derive(Default)]
struct RunForm { image: String, name: String, ports: String, env: String, volume: String }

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
    /// Hide-keys of removes whose command is running: still hidden, so the item does not flash back before the next list.
    settling: HashSet<String>,
    /// Keys whose command finished; they stop being hidden when the next list arrives (a failed remove shows again then).
    released: HashSet<String>,
    /// None when the platform has no tray: closing the window then quits.
    tray: Option<tray::Tray>,
    tray_rx: Receiver<tray::Cmd>,
    tray_tip: String,
    /// Whether Tender starts at login, read from the system each time Settings opens.
    login_on: bool,
    /// Quit was chosen in the tray menu: the close that follows must not hide the window again.
    quitting: bool,
}

fn new_machine_form() -> (podman::NewMachine, String) {
    (podman::NewMachine { name: String::new(), cpus: 2, mem_mb: 2048, disk_gb: 50, rootful: false, start: false }, String::new())
}

/// Ids of the running containers in a Containers list.
fn running_ids(list: Option<&Value>) -> Vec<String> {
    list.and_then(Value::as_array).into_iter().flatten().filter(|c| s(c, "State") == "running").map(|c| s(c, "Id").to_string()).collect()
}



impl App {
    fn new(cc: &eframe::CreationContext<'_>, instance: Option<std::net::TcpListener>) -> Self {
        let cfg = Settings::load();
        i18n::set(&cfg.lang);
        fonts::install(&cc.egui_ctx);
        apply_theme(&cc.egui_ctx, cfg.theme);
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
            offline: None, viewer: None, confirm: None, rename: None, run: None, machine: None, ask: None,
            path_edit: cfg.path.clone(), cfg, detecting: false, update_checked: false, wsl_stopped: None, upgrading: None, conns: None, selected: HashSet::new(), generation: 0, pending: vec![], settling: HashSet::new(), released: HashSet::new(), tray, tray_rx, tray_tip: String::new(), login_on: false, quitting: false,
        };
        app.pick_engine(&cc.egui_ctx);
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
        // Pending removes were aimed at the old host: run them now, before the binary and connection change under them.
        let failed = self.flush_pending();
        self.generation += 1;
        podman::set_binary(&self.cfg.path);
        podman::set_connection(&self.cfg.conn_engine, &self.cfg.connection);
        self.conns = None;
        self.selected.clear();
        self.data.clear();
        self.stats.clear();
        self.hist.clear();
        (self.offline, self.status, self.update) = (None, failed.into_iter().next().map(|e| (false, e, Instant::now())), None);
        (self.force, self.fetching, self.stats_fetching) = (true, false, false);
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

    /// Makes the saved setting match what the system really has.
    fn read_login(&mut self) {
        self.login_on = login::is_enabled();
        if self.cfg.launch_at_login != self.login_on { self.cfg.launch_at_login = self.login_on; self.cfg.save(); }
    }

    /// Lists the engine's contexts / connections for Settings; only while that page is open, and never for nerdctl.
    fn fetch_conns(&mut self, ctx: &egui::Context) {
        if self.tab != Tab::Settings || self.detecting || engine() == Engine::Nerdctl { return; }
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
        let (tx, ctx, generation) = (self.tx.clone(), ctx.clone(), self.generation);
        std::thread::spawn(move || {
            let _ = tx.send(Msg::Update(generation, podman::check_update()));
            ctx.request_repaint();
        });
    }

    /// `full`: the tab was just opened or Refresh was pressed, so volume sizes are read again; a timed poll keeps the ones it has.
    fn fetch(&mut self, ctx: &egui::Context, full: bool) {
        self.fetching = true;
        self.last_fetch = Instant::now();
        let prev = if self.tab == Tab::Volumes { self.data.get(&Tab::Volumes).cloned() } else { None };
        let (tab, tx, ctx, generation) = (self.tab, self.tx.clone(), ctx.clone(), self.generation);
        std::thread::spawn(move || {
            let r = match tab {
                Tab::Containers => podman::json(&["ps", "-a", "--format", "json"]),
                Tab::Images => podman::json(&["images", "--format", "json"]),
                Tab::Volumes => podman::json(&["volume", "ls", "--format", "json"]).map(|rows| {
                    let carried = podman::volumes_with_usage(rows.clone(), Some(prev.as_ref().unwrap_or(&Value::Null)));
                    if !full { return carried; }
                    // The list now with the sizes it had; df can take long on a big store, so fresh sizes follow.
                    let _ = tx.send(Msg::Data(generation, tab, Ok(carried), true));
                    ctx.request_repaint();
                    podman::volumes_with_usage(rows, None)
                }),
                Tab::Networks => podman::json(&["network", "ls", "--format", "json"]),
                Tab::Pods => podman::json(&["pod", "ps", "--format", "json"]),
                Tab::Machines => podman::json(&["machine", "list", "--format", "json"]),
                Tab::System => (|| {
                    let version = podman::query(&["--version"])?;
                    let info = podman::json(&["info", "--format", "json"])?;
                    let df = podman::json(&["system", "df", "--format", "json"])?;
                    Ok(serde_json::json!({ "version": version, "info": info, "df": df }))
                })(),
                Tab::Settings => Ok(Value::Null),
            };
            let _ = tx.send(Msg::Data(generation, tab, r, false));
            ctx.request_repaint();
        });
    }

    fn fetch_stats(&mut self, ctx: &egui::Context) {
        self.stats_fetching = true;
        self.last_stats = Instant::now();
        let (tx, ctx, generation) = (self.tx.clone(), ctx.clone(), self.generation);
        std::thread::spawn(move || {
            let r = podman::json(&["stats", "--no-stream", "--format", "json"]).map(|v| podman::parse_stats(&v));
            let _ = tx.send(Msg::Stats(generation, r));
            ctx.request_repaint();
        });
    }

    /// Runs every pending remove now and waits for them (side by side, each given `FLUSH_SECS`). For a quit or an engine
    /// switch, when the UI cannot wait for the usual messages. Returns the errors.
    fn flush_pending(&mut self) -> Vec<String> {
        let jobs = std::mem::take(&mut self.pending);
        self.settling.clear();
        std::thread::scope(|sc| {
            let runs: Vec<_> = jobs.iter().map(|p| sc.spawn(|| podman::run_within(&p.args.iter().map(String::as_str).collect::<Vec<_>>(), FLUSH_SECS))).collect();
            runs.into_iter().filter_map(|r| r.join().ok().and_then(Result::err)).collect()
        })
    }

    /// Keys of everything a remove has hidden, for the lists.
    fn hidden(&self) -> HashSet<String> {
        self.pending.iter().flat_map(|p| p.keys.iter().cloned()).chain(self.settling.iter().cloned()).collect()
    }

    /// Runs a CLI command in the background, reports the result, then refreshes.
    fn exec(&mut self, ctx: &egui::Context, args: Vec<String>, done: String) { self.exec_hiding(ctx, args, done, vec![]); }

    /// `exec` for a remove: its hide-keys stay hidden until the command has finished and a list has arrived.
    fn exec_hiding(&mut self, ctx: &egui::Context, args: Vec<String>, done: String, keys: Vec<String>) {
        self.settling.extend(keys.iter().cloned());
        self.busy += 1;
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let a: Vec<&str> = args.iter().map(String::as_str).collect();
            let _ = tx.send(Msg::Done(podman::run(&a).map(|_| if done.is_empty() { tf!("{cli} {args}  (done)", cli = engine().cli(), args = args.join(" ")) } else { done }), keys));
            ctx.request_repaint();
        });
    }

    fn stop_wsl(&mut self, ctx: &egui::Context) {
        self.busy += 1;
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(Msg::WslStopped(podman::stop_wsl()));
            ctx.request_repaint();
        });
    }

    fn view(&mut self, ctx: &egui::Context, title: String, logs_of: Option<String>, args: Vec<String>) {
        // Reloading the same window keeps its text, follow and search so refreshes do not flicker.
        self.viewer = Some(match self.viewer.take().filter(|v| v.title == title) {
            Some(v) => Viewer { logs_of, last: Instant::now(), loading: true, ..v },
            None => Viewer { loading: true, ..Viewer::new(title.clone(), t("Loading…").into(), logs_of) },
        });
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let a: Vec<&str> = args.iter().map(String::as_str).collect();
            let is_logs = a[0] == "logs";
            let r = if is_logs { podman::logs(a[1]) } else { podman::run(&a) };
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
                Msg::Data(generation, tab, r, more) => {
                    if !more { self.fetching = false; }
                    if generation != self.generation { continue; } // from before an engine or connection switch
                    if !more { let gone = std::mem::take(&mut self.released); self.settling.retain(|k| !gone.contains(k)); }
                    match r {
                        Ok(v) => {
                            self.offline = None;
                            if tab == Tab::Containers { prune_selection(&mut self.selected, &v); }
                            self.data.insert(tab, v);
                        }
                        Err(e) => self.offline = Some(e),
                    }
                }
                Msg::Stats(generation, r) => {
                    self.stats_fetching = false;
                    if generation != self.generation { continue; }
                    // podman errors when nothing runs; that just means no numbers.
                    self.stats = r.unwrap_or_default().into_iter().map(|s| (s.id.clone(), s)).collect();
                    let t = totals(self.stats.values());
                    self.hist.push_back((t.cpu, t.mem));
                    if self.hist.len() > 120 { self.hist.pop_front(); }
                }
                // From before an engine switch, it would name the old engine's versions under the new one's name.
                Msg::Update(generation, r) => if generation == self.generation { self.update = r.ok().filter(|u| u.newer); },
                Msg::TenderUpdate(r) => self.tender_update = r.ok().filter(|u| u.newer),
                Msg::TenderInstalled(r) => {
                    self.installing = false;
                    match r {
                        Ok(()) => { self.quitting = true; ctx.send_viewport_cmd(egui::ViewportCommand::Close); }
                        Err(e) => self.status = Some((false, e, Instant::now())),
                    }
                }
                Msg::Upgrading(l) => self.upgrading = Some(l),
                Msg::Upgraded(r) => {
                    self.busy = self.busy.saturating_sub(1);
                    self.upgrading = None;
                    if r.is_ok() { self.update = None; self.force = true; }
                    self.status = Some((r.is_ok(), r.unwrap_or_else(|e| e), Instant::now()));
                }
                Msg::Done(r, keys) => {
                    self.released.extend(keys);
                    self.busy = self.busy.saturating_sub(1);
                    self.status = Some(match r { Ok(m) => (true, m, Instant::now()), Err(e) => (false, e, Instant::now()) });
                    self.force = true; // refresh right away
                }
                Msg::WslStopped(r) => {
                    self.busy = self.busy.saturating_sub(1);
                    match r {
                        Ok(d) => { self.data.clear(); self.stats.clear(); self.offline = None; self.status = Some((true, tf!("Stopped WSL distro {d}", d = d), Instant::now())); self.wsl_stopped = Some(d); }
                        Err(e) => self.status = Some((false, e, Instant::now())),
                    }
                }
                // A detection the user overtook by picking an engine (or connection) must not undo that pick.
                Msg::Engine(generation, _, _) if generation != self.generation => {}
                Msg::Engine(_, e, bin) => {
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
                        v.text = r.unwrap_or_else(|e| e);
                        (v.loading, v.last) = (false, Instant::now()); // the 2 s of Follow count from the answer, so slow reloads never overlap
                        if v.text.trim().is_empty() { v.text = t("(no output)").into(); }
                    }
                }
            }
        }
    }

    /// Ctrl/⌘+F and Esc. Runs before anything is drawn and consumes the keys, so a text field never sees them.
    fn keys(&mut self, ctx: &egui::Context) {
        // Read from Tender's own state, not egui's layer order: that keeps every window ever shown, closed ones included.
        // A dialog blocks the rest of the window, so at most one is open, and it is above the log window.
        let dialog = self.confirm.is_some() || self.rename.is_some() || self.run.is_some() || self.machine.is_some() || self.ask.is_some();
        if !dialog && ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::F)) {
            ctx.memory_mut(|m| m.request_focus(egui::Id::unique(if self.viewer.is_some() { "viewer-find" } else { "filter" })));
        }
        // Esc closes the dialog, else the log window, else ends a selection; with none of them it is left to the text fields.
        if (dialog || self.viewer.is_some() || !self.selected.is_empty()) && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            if dialog { (self.confirm, self.rename, self.run, self.machine, self.ask) = (None, None, None, None, None); }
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
                self.pending.push(Pending { keys, args, done, due: Instant::now() + Duration::from_secs(UNDO_SECS) });
                ctx.request_repaint();
            }
            Act::Logs(id) => self.view(ctx, tf!("Logs · {id}", id = &id[..12.min(id.len())]), Some(id.clone()), vec!["logs".into(), id]),
            Act::Inspect(t, a) => self.view(ctx, tf!("Inspect · {name}", name = t), None, a),
            Act::Shell(id) => {
                self.busy += 1;
                let (tx, ctx) = (self.tx.clone(), ctx.clone());
                std::thread::spawn(move || {
                    let _ = tx.send(Msg::Done(podman::open_shell(&id).map(|_| tf!("Opened a shell in {id}", id = &id[..12.min(id.len())])), vec![]));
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
        // The close button hides the window to the tray; only Quit (or no tray at all) ends the app.
        if self.tray.is_some() && !self.quitting && ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        }
        while let Ok(c) = self.tray_rx.try_recv() {
            match c {
                tray::Cmd::Open => for cmd in [egui::ViewportCommand::Visible(true), egui::ViewportCommand::Minimized(false), egui::ViewportCommand::Focus] { ctx.send_viewport_cmd(cmd); },
                tray::Cmd::StopAll => {
                    self.busy += 1;
                    let (tx, ctx) = (self.tx.clone(), ctx.clone());
                    std::thread::spawn(move || {
                        // A fresh list: the one on screen stops refreshing while the window is hidden in the tray.
                        let r = podman::json(&["ps", "-a", "--format", "json"]).and_then(|v| {
                            let running = running_ids(Some(&v));
                            if running.is_empty() { return Ok(t("No containers are running").into()); }
                            let args: Vec<&str> = std::iter::once("stop").chain(running.iter().map(String::as_str)).collect();
                            podman::run(&args).map(|_| tf!("Stopped {n} containers", n = running.len()))
                        });
                        let _ = tx.send(Msg::Done(r, vec![]));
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
            let running = running_ids(self.data.get(&Tab::Containers)).into_iter().filter(|id| !hidden.contains(&format!("c:{id}"))).count();
            let total = total - self.data.get(&Tab::Containers).and_then(Value::as_array).into_iter().flatten().filter(|c| hidden.contains(&format!("c:{}", s(c, "Id")))).count();
            let tip = tf!("Tender · {running} of {total} running", running = running, total = total);
            if tip != self.tray_tip { tray.set_tooltip(&tip); self.tray_tip = tip; }
        }
        let now = Instant::now();
        let (due, wait): (Vec<_>, Vec<_>) = std::mem::take(&mut self.pending).into_iter().partition(|p| p.due <= now);
        self.pending = wait;
        for p in due { self.exec_hiding(ctx, p.args, p.done, p.keys); }
        if let Some(next) = self.pending.iter().map(|p| p.due).min() { ctx.request_repaint_after(next.saturating_duration_since(now)); }
    }

    /// Whatever way Tender ends, removes still in their Undo window run first.
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) { self.flush_pending(); }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.keys(&ctx);
        // Successes fade; errors stay (they have a Details button). The 1 s repaint below makes this happen while idle. "Updating…" lasts as long as the update.
        if self.upgrading.is_none() && self.status.as_ref().is_some_and(|(ok, _, at)| *ok && at.elapsed() >= Duration::from_secs(6)) { self.status = None; }
        let is_podman = engine() == Engine::Podman;
        if !is_podman && matches!(self.tab, Tab::Pods | Tab::Machines) { self.tab = Tab::Containers; }
        // Poll only the visible tab, and only while the window is focused: keeps CPU and RAM near zero.
        let focused = ctx.input(|i| i.viewport().focused.unwrap_or(true));
        let due = self.cfg.refresh > 0 && focused && self.last_fetch.elapsed() >= Duration::from_secs(self.cfg.refresh);
        if self.tab != Tab::Settings && !self.detecting && self.wsl_stopped.is_none() && !self.fetching && (self.force || due || !self.data.contains_key(&self.tab)) {
            let full = self.force || !self.data.contains_key(&self.tab);
            self.force = false;
            self.fetch(&ctx, full);
            // The sidebar pulse lives on every tab, but only Containers and System need it fresh.
            let hot = matches!(self.tab, Tab::Containers | Tab::System);
            if !self.stats_fetching && (hot || self.hist.is_empty() || self.last_stats.elapsed() >= Duration::from_secs(15)) { self.fetch_stats(&ctx); }
        }
        ctx.request_repaint_after(Duration::from_secs(1));

        let mut act: Option<Act> = None;
        let mut switch: Option<Tab> = None;
        let running = self.data.get(&Tab::Containers).and_then(Value::as_array)
            .map_or(0, |a| a.iter().filter(|c| s(c, "State") == "running").count());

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
                    let badge = (tb == Tab::Containers && running > 0).then_some(running);
                    spots.push((tb, nav_item(ui, &p, tb, tab_icon(tb), tab_name(tb), badge, self.tab, &mut switch)));
                }
                ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                    spots.push((Tab::Settings, nav_item(ui, &p, Tab::Settings, tab_icon(Tab::Settings), tab_name(Tab::Settings), None, self.tab, &mut switch)));
                    ui.add_space(8.0);
                    let room = ui.available_height();
                    let h = if room >= PULSE_FULL + 8.0 { PULSE_FULL } else if room >= PULSE_COMPACT + 8.0 { PULSE_COMPACT } else { 0.0 };
                    if h > 0.0 { pulse(ui, &totals(self.stats.values()), &self.hist, h); }
                });
                if let Some((_, r)) = spots.iter().find(|(t, _)| *t == self.tab) {
                    let y = ctx.animate_value_with_time(egui::Id::unique("nav-indicator"), r.top(), 0.18);
                    let on = egui::Rect::from_min_size(egui::pos2(r.left(), y), r.size());
                    let bar = egui::Rect::from_center_size(egui::pos2(on.left() + 1.5, on.center().y), egui::vec2(3.0, 16.0));
                    ui.painter().set(slot, egui::Shape::Vec(vec![
                        egui::epaint::RectShape::new(on, 8.0, p.surface, egui::Stroke::new(1.0, Palette::tint(p.border, 0.8)), egui::StrokeKind::Inside).into(),
                        egui::epaint::RectShape::filled(bar, 2.0, p.accent).into(),
                    ]));
                }
            });

        let mut details: Option<String> = None;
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
                                ui.label(RichText::new(tf!("Connection: {name}", name = conn)).size(11.5).color(p.accent));
                            }).response.on_hover_text(t("Every command goes to this connection; change it in Settings"));
                        }
                        if self.busy > 0 { ui.spinner(); ui.label(RichText::new(t("Working…")).size(12.5)); }
                        match &self.status {
                            Some((ok, m, _)) => {
                                if !*ok && ui.link(RichText::new(t("Details")).size(12.5)).on_hover_text(t("Show the full error")).clicked() { details = Some(m.clone()); }
                                ui.add(egui::Label::new(RichText::new(m.lines().next().unwrap_or("")).size(12.5).color(if *ok { p.running } else { p.danger })).truncate());
                            }
                            None if self.offline.is_some() => { ui.label(RichText::new(tf!("{engine} not reachable", engine = engine().label())).size(12.5).color(p.danger)); }
                            None => { ui.label(RichText::new(t("Ready")).size(12.5).color(p.muted)); }
                        }
                    });
                });
            });
        });

        let mut dismiss = false;
        let mut upgrade = false;
        let (mut tender_later, mut tender_install) = (false, false);
        let mut new_machine = false;
        egui::CentralPanel::default().frame(egui::Frame::new().fill(p.bg).inner_margin(egui::Margin::symmetric(24, 18))).show(ui, |ui| {
            if self.installing {
                banner(ui, p.warn, Icon::Refresh, semi(t("Downloading the new Tender…"), 13.0), |ui| { ui.spinner(); });
            } else if let Some(u) = &self.tender_update {
                let text = tf!("Tender {latest} is available (you have {current}).", latest = u.latest, current = u.current);
                banner(ui, p.warn, Icon::Info, RichText::new(text), |ui| {
                    if action(ui, t("Later"), t("Hide until next launch"), Tone::Neutral) { tender_later = true; }
                    if selfupdate::can_install() && action(ui, t("Update"), t("Downloads and installs it, then restarts Tender"), Tone::Primary) { tender_install = true; }
                    if action(ui, t("What's new"), t("Open the release page"), Tone::Neutral) { podman::open_url(&u.url); }
                });
            }
            if let Some(l) = &self.upgrading {
                let text = format!("{}  {}", tf!("Updating {engine}…", engine = engine().label()), l);
                banner(ui, p.warn, Icon::Refresh, semi(text, 13.0), |ui| { ui.spinner(); });
            } else if let Some(u) = &self.update {
                let text = tf!("{engine} {latest} is available (you have {current}).", engine = engine().label(), latest = u.latest, current = u.current);
                banner(ui, p.warn, Icon::Info, RichText::new(text), |ui| {
                    if action(ui, t("Later"), t("Hide until next launch"), Tone::Neutral) { dismiss = true; }
                    if podman::can_upgrade() && action(ui, t("Update"), &podman::upgrade_hint(), Tone::Primary) { upgrade = true; }
                    if !u.url.is_empty() && action(ui, t("What's new"), t("Open the release page"), Tone::Neutral) { podman::open_url(&u.url); }
                });
            }
            if self.detecting && self.tab != Tab::Settings {
                ui.horizontal(|ui| { ui.spinner(); ui.label(t("Looking for a container engine…")); });
                return;
            }
            if let Some(d) = self.wsl_stopped.clone() {
                let text = tf!("WSL distro {d} is stopped. Tender does not start it until you ask.", d = d);
                banner(ui, p.warn, Icon::Warn, RichText::new(text), |ui| {
                    if action(ui, t("Start distro"), t("Start it again, with its containers"), Tone::Primary) {
                        self.wsl_stopped = None;
                        podman::keep_wsl_alive();
                        self.force = true;
                    }
                });
                if self.tab != Tab::Settings { return; }
            }
            if let Some(e) = &self.offline {
                // Two very different first-run problems: no CLI at all, or a CLI with no engine to talk to.
                let label = engine().label();
                let missing = e.starts_with(&podman::not_found_prefix());
                let mut text = if missing { e.clone() } else { tf!("{label} is not reachable: {reason}", label = label, reason = e.lines().next().unwrap_or("")) };
                if missing {
                    text = format!("{text}\n{}", t("Tender works with Podman, Docker and nerdctl. Pick one in Settings."));
                } else if !is_podman {
                    text = format!("{text}\n{}", if engine() == Engine::Docker { t("Start Docker Desktop, Colima, OrbStack or Rancher Desktop, then Refresh.") } else { t("Start Rancher Desktop (containerd), Finch or Lima, then Refresh.") });
                }
                banner(ui, p.danger, Icon::Warn, RichText::new(text), |ui| {
                    if missing {
                        if action(ui, t("Open Settings"), t("Choose the engine or set the path to its CLI"), Tone::Neutral) { switch = Some(Tab::Settings); }
                    } else if is_podman {
                        if action(ui, t("New machine"), t("Create a Podman machine"), Tone::Neutral) { new_machine = true; }
                        if action(ui, t("Start default machine"), "podman machine start", Tone::Primary) { act = Some(Act::Exec(vec!["machine".into(), "start".into()], t("Started the default machine").into())); }
                    } else if action(ui, t("Refresh"), t("Try again"), Tone::Primary) { self.force = true; }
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
                    if icon_button(ui, Icon::Refresh, t("Reload this list now"), true) { self.force = true; }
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
                egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| self.settings_page(ui));
                return;
            }
            let hidden = self.hidden();
            // Which key the removes of this tab use; "-" matches nothing.
            let (prefix, field) = match self.tab { Tab::Containers => ("c:", "Id"), Tab::Volumes => ("v:", "Name"), Tab::Networks => ("n:", "name"), _ => ("-", "") };
            let rows = without_pending(self.data.get(&self.tab).and_then(Value::as_array).map_or(&[], Vec::as_slice), prefix, field, &hidden);
            let rows: &[Value] = &rows;
            if self.offline.is_some() { return; } // do not show stale rows under the error banner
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
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| match self.tab {
                Tab::Settings => {}
                Tab::Containers => containers(ui, rows, &f, self.state_filter, &self.stats, &mut self.selected, &mut act),
                Tab::Images => images(ui, rows, &f, &hidden, &mut act),
                Tab::Volumes => volumes(ui, rows, &f, &mut act),
                Tab::Networks => networks(ui, rows, &f, &mut act),
                Tab::Pods => pods(ui, rows, &f, &mut act),
                Tab::Machines => machines(ui, rows, &mut act),
                Tab::System => system(ui, self.data.get(&Tab::System), &self.stats, &self.hist, &mut act),
            });
        });

        // Undo: floating toasts at the bottom right, newest nearest the status line. Each one fades in and counts down in a thin bar.
        let mut undo: Option<usize> = None;
        if !self.pending.is_empty() {
            let now = Instant::now();
            let width = (ctx.content_rect().width() - 32.0).clamp(200.0, 360.0);
            egui::Area::new(egui::Id::unique("toasts")).order(egui::Order::Foreground).anchor(egui::Align2::RIGHT_BOTTOM, [-16.0, -42.0]).show(&ctx, |ui| {
                ui.set_width(width);
                ui.spacing_mut().item_spacing.y = 8.0;
                for (i, pend) in self.pending.iter().enumerate() {
                    if toast(ui, &p, &pend.done, pend.due.saturating_duration_since(now).as_secs_f32()) { undo = Some(i); }
                }
            });
            ctx.request_repaint_after(Duration::from_millis(33));
        }
        if let Some(i) = undo { self.pending.remove(i); }

        if dismiss { self.update = None; }
        if tender_later { self.tender_update = None; }
        if let Some(u) = tender_install.then(|| self.tender_update.take()).flatten() {
            self.installing = true;
            let (tx, ctx) = (self.tx.clone(), ctx.clone());
            std::thread::spawn(move || {
                let _ = tx.send(Msg::TenderInstalled(selfupdate::install(&u)));
                ctx.request_repaint();
            });
        }
        if upgrade {
            self.update = None; // hides the button while it runs, so it cannot start twice
            self.busy += 1;
            self.status = Some((true, tf!("Updating {engine}…", engine = engine().label()), Instant::now()));
            self.upgrading = Some(t("Starting…").into());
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
        if let Some(t) = switch { self.tab = t; self.filter.clear(); self.force = true; self.fetching = false; self.fetch_conns(&ctx); if t == Tab::Settings { self.read_login(); } }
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
        let g = ui.painter().layout_no_wrap(txt, strong(11.0), p.accent);
        let w = (g.size().x + 14.0).max(22.0);
        let pill = egui::Rect::from_center_size(egui::pos2(rect.right() - 10.0 - w / 2.0, cy), egui::vec2(w, 18.0));
        ui.painter().rect_filled(pill, 9.0, Palette::tint(p.accent, 0.16));
        ui.painter().galley(pill.center() - g.size() / 2.0, g, p.accent);
    }
    if resp.clicked() { *switch = Some(tab); }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    rect
}

/// One Undo toast; true when Undo was pressed. `left` is the seconds still to go (of `UNDO_SECS`).
fn toast(ui: &mut egui::Ui, p: &Palette, text: &str, left: f32) -> bool {
    let k = ((UNDO_SECS as f32 - left) / 0.2).clamp(0.0, 1.0);
    let k = 1.0 - (1.0 - k).powi(3);
    let mut undo = false;
    ui.scope(|ui| {
        ui.set_opacity(k);
        ui.add_space((1.0 - k) * 12.0);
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

/// A dialog: dimmed backdrop, rounded surface, title. Esc closes it (see `App::keys`).
fn modal<R>(ctx: &egui::Context, key: &str, width: f32, title: &str, body: impl FnOnce(&mut egui::Ui) -> R) -> egui::ModalResponse<R> {
    let dark = ctx.theme() == egui::Theme::Dark;
    let p = pal(dark);
    let id = egui::Id::unique(key);
    let frame = egui::Frame::new().fill(p.surface).stroke(egui::Stroke::new(1.0, p.border)).corner_radius(14).inner_margin(egui::Margin::same(22))
        .shadow(ctx.global_style().visuals.window_shadow);
    egui::Modal::new(id)
        .area(egui::Modal::default_area(id).order(egui::Order::Middle))
        .frame(frame)
        .backdrop_color(Color32::from_black_alpha(if dark { 150 } else { 90 }))
        .show(ctx, |ui| {
            ui.set_width(width.min(ctx.content_rect().width() - 48.0));
            ui.spacing_mut().item_spacing.y = 8.0;
            ui.label(semi(title, 17.0));
            ui.add_space(4.0);
            // Scrolls when taller than the window (Run form at 760x480 and 150%), so its buttons stay reachable.
            egui::ScrollArea::vertical().max_height((ctx.content_rect().height() - 120.0).max(120.0)).auto_shrink([false, true]).show(ui, body).inner
        })
}

/// The row of buttons that ends a dialog: Cancel, then the main one on its right.
fn dialog_buttons(ui: &mut egui::Ui, main: impl FnOnce(&mut egui::Ui) -> bool) -> (bool, bool) {
    let (mut go, mut cancel) = (false, false);
    ui.add_space(8.0);
    ui.horizontal(|ui| ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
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
        let mut reset = false;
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
            if let Some(i) = seg_row(ui, t("Refresh lists every"), t("Only the open tab refreshes, and only while this window is focused. With Off, use the Refresh button."), &names, steps.iter().position(|s| s.1 == self.cfg.refresh).unwrap_or(usize::MAX)) {
                self.cfg.refresh = steps[i].1;
                changed = true;
            }
            let mut on = self.cfg.check_updates;
            let mut flipped = false;
            setting_row(ui, &tf!("Check for new versions of Tender and {engine} when the app starts", engine = engine().label()), t("Contacts github.com once per launch; nothing about your machine or containers is sent."), 38.0, |ui| flipped = toggle(ui, &mut on).changed());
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
                changed = true;
                repick = true;
            }
            let cli = engine().cli();
            let exe = if cfg!(windows) { format!("{cli}.exe") } else { cli.to_string() };
            let needs = match engine() {
                Engine::Podman => t("Tender only needs the Podman CLI; the Podman Desktop app is not required."),
                Engine::Docker => t("Tender only needs the Docker CLI and an engine to talk to (Docker Desktop, Colima, OrbStack or Rancher Desktop)."),
                Engine::Nerdctl => t("Tender needs nerdctl, or Finch (give the path to finch). Rancher Desktop in containerd mode and Lima provide nerdctl."),
            };
            let leave = if cfg!(windows) { tf!("Leave empty to find {cli} automatically, or give the full path to {exe}, or a command for a CLI inside WSL such as wsl -d Ubuntu -u root {cli}.", cli = cli, exe = exe) } else { tf!("Leave empty to find {cli} automatically, or give the full path to {exe}.", cli = cli, exe = exe) };
            setting_block(ui, t("Executable"), &format!("{needs} {leave}"), |ui| {
                ui.horizontal_wrapped(|ui| {
                    let w = (ui.available_width() - 170.0).clamp(120.0, 420.0);
                    input(ui, &mut self.path_edit, &tf!("{cli}  (found automatically)", cli = cli), w);
                    if action(ui, t("Apply"), &tf!("Use this {cli} executable", cli = cli), Tone::Primary) {
                        self.cfg.path = self.path_edit.trim().to_string();
                        changed = true;
                        repick = true;
                        test = true;
                    }
                    if action(ui, t("Test"), &tf!("Run {cli} --version", cli = cli), Tone::Neutral) { test = true; }
                });
            });
            if engine() != Engine::Nerdctl {
                setting_block(ui, t("Connection"), t("Every command Tender runs goes to this one. The engine's own default is never changed."), |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                        match &self.conns {
                            None => { ui.label(RichText::new(t("Loading…")).color(p.muted)); }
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
                if action(ui, t("Reset to defaults"), t("Restore every setting"), Tone::Danger) { reset = true; }
            });
            if let Some(path) = Settings::path() {
                setting_block(ui, "", &tf!("Settings file: {path}", path = path.display()), |_| {});
            }
        });

        if reset {
            if self.login_on && let Err(e) = login::set(false) { self.status = Some((false, e, Instant::now())); } else { self.login_on = false; }
            self.cfg = Settings::default();
            i18n::set(&self.cfg.lang);
            self.path_edit.clear();
            repick = true;
            set_theme = Some(egui::ThemePreference::System);
            set_zoom = Some(1.0);
            changed = true;
        }
        if let Some(p) = set_theme { self.cfg.theme = p; apply_theme(&ctx, p); changed = true; }
        if let Some(z) = set_zoom { self.cfg.zoom = z; ctx.set_zoom_factor(z); changed = true; }
        if changed { self.cfg.save(); }
        if repick { self.pick_engine(&ctx); }
        if refetch { self.fetch_conns(&ctx); }
        if test { self.exec(&ctx, vec!["--version".into()], String::new()); }
    }
}

impl App {
    fn dialogs(&mut self, ctx: &egui::Context) {
        let p = pal(ctx.theme() == egui::Theme::Dark);
        let mut exec: Option<(Vec<String>, String)> = None;
        let mut view: Option<(String, Option<String>, Vec<String>)> = None;

        if let Some((msg, args, done, verb)) = self.confirm.clone() {
            let (mut go, mut cancel) = (false, false);
            let r = modal(ctx, "confirm", 400.0, t("Are you sure?"), |ui| {
                ui.label(&msg);
                (go, cancel) = dialog_buttons(ui, |ui| action(ui, &verb, t("Confirm"), Tone::DangerSolid));
            });
            if go { exec = Some((args, done)); self.confirm = None; }
            else if cancel || r.backdrop_response.clicked() { self.confirm = None; }
        }

        if let Some(f) = self.rename.as_mut() {
            let (mut go, mut cancel) = (false, false);
            let r = modal(ctx, "rename", 400.0, t("Rename container"), |ui| {
                let field = crate::widgets::field(ui, t("Name"), &mut f.text, "");
                if std::mem::take(&mut f.focus) { field.request_focus(); }
                // Enter only counts when typed in this field, not in another window's.
                let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if f.tried && let Some(m) = rename_problem(&f.old, &f.text) { ui.label(RichText::new(m).color(p.danger)); }
                let (g, c) = dialog_buttons(ui, |ui| action(ui, t("Rename"), t("Rename the container"), Tone::Primary));
                go = g || enter;
                cancel = c;
            });
            let mut close = cancel || r.backdrop_response.clicked();
            if go {
                f.tried = true;
                if rename_problem(&f.old, &f.text).is_none() {
                    let new = f.text.trim().to_string();
                    exec = Some((vec!["rename".into(), f.id.clone(), new.clone()], tf!("Renamed {old} to {new}", old = f.old, new = new)));
                    close = true;
                }
            }
            if close { self.rename = None; }
        }

        if let Some((kind, text)) = self.ask.as_mut() {
            let (title, label, hint, key) = match kind {
                Ask::Pull => (t("Pull image"), t("Image"), "docker.io/library/nginx:latest", "ask-pull"),
                Ask::Volume => (t("New volume"), t("Name"), t("volume name"), "ask-volume"),
                Ask::Network => (t("New network"), t("Name"), t("network name"), "ask-network"),
            };
            let (mut go, mut cancel) = (false, false);
            let r = modal(ctx, key, 420.0, title, |ui| {
                let r = crate::widgets::field(ui, label, text, hint);
                r.request_focus();
                let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
                let (g, c) = dialog_buttons(ui, |ui| action(ui, t("OK"), t("Confirm"), Tone::Primary));
                go = g || enter;
                cancel = c;
            });
            let mut close = cancel || r.backdrop_response.clicked();
            if go && !text.trim().is_empty() {
                let t = text.trim().to_string();
                exec = Some(match kind {
                    Ask::Pull => (vec!["pull".into(), t.clone()], tf!("Pulled {name}", name = t)),
                    Ask::Volume => (vec!["volume".into(), "create".into(), t.clone()], tf!("Created volume {name}", name = t)),
                    Ask::Network => (vec!["network".into(), "create".into(), t.clone()], tf!("Created network {name}", name = t)),
                });
                close = true;
            }
            if close { self.ask = None; }
        }

        // The two forms keep what was typed when the backdrop is clicked by accident: only Cancel and Esc close them.
        if let Some(f) = self.run.as_mut() {
            let (mut go, mut cancel) = (false, false);
            modal(ctx, "run", 440.0, t("Run a container"), |ui| {
                for (label, val, hint) in [
                    (t("Image"), &mut f.image, "nginx:latest"),
                    (t("Name"), &mut f.name, t("optional")),
                    (t("Ports"), &mut f.ports, "8080:80, 5432:5432"),
                    (t("Env"), &mut f.env, "KEY=value, OTHER=1"),
                    (t("Volume"), &mut f.volume, "myvol:/data"),
                ] { crate::widgets::field(ui, label, val, hint); }
                (go, cancel) = dialog_buttons(ui, |ui| action(ui, t("Run"), t("Start the container"), Tone::Primary));
            });
            let mut close = cancel;
            if go && !f.image.trim().is_empty() {
                let mut a: Vec<String> = vec!["run".into(), "-d".into()];
                if !f.name.trim().is_empty() { a.extend(["--name".into(), f.name.trim().into()]); }
                for (flag, list) in [("-p", &f.ports), ("-e", &f.env), ("-v", &f.volume)] {
                    for item in list.split(',').map(str::trim).filter(|x| !x.is_empty()) {
                        a.extend([flag.to_string(), item.to_string()]);
                    }
                }
                a.push(f.image.trim().into());
                exec = Some((a, tf!("Started a container from {image}", image = f.image.trim())));
                close = true;
            }
            if close { self.run = None; }
        }

        if let Some((m, err)) = self.machine.as_mut() {
            let (mut go, mut cancel) = (false, false);
            modal(ctx, "new-machine", 440.0, t("New machine"), |ui| {
                crate::widgets::field(ui, t("Name"), &mut m.name, "podman-machine-dev");
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 16.0;
                    ui.vertical(|ui| { ui.label(semi(t("CPUs"), 12.5).color(p.muted)); ui.add(egui::DragValue::new(&mut m.cpus).range(1..=64)); });
                    ui.vertical(|ui| { ui.label(semi(t("Memory (MB)"), 12.5).color(p.muted)); ui.add(egui::DragValue::new(&mut m.mem_mb).range(512..=262144).speed(64)); });
                    ui.vertical(|ui| { ui.label(semi(t("Disk (GB)"), 12.5).color(p.muted)); ui.add(egui::DragValue::new(&mut m.disk_gb).range(1..=4096)); });
                });
                ui.add_space(4.0);
                for (on, text) in [(&mut m.rootful, t("Rootful (can use ports below 1024)")), (&mut m.start, t("Start it after creating"))] {
                    ui.horizontal(|ui| {
                        check_box(ui, on);
                        if ui.add(egui::Label::new(text).sense(egui::Sense::click())).clicked() { *on = !*on; }
                    });
                }
                let note = if cfg!(windows) { format!("{}\n{}", t("Creating downloads the machine image the first time and can take minutes."), t("On WSL only one machine runs at a time, so starting this one stops the others.")) } else { t("Creating downloads the machine image the first time and can take minutes.").to_string() };
                ui.label(RichText::new(note).size(12.0).color(p.muted));
                if !err.is_empty() { ui.label(RichText::new(err.as_str()).color(p.danger)); }
                (go, cancel) = dialog_buttons(ui, |ui| action(ui, t("Create"), t("Create the machine"), Tone::Primary));
            });
            let mut close = cancel;
            if go {
                match podman::machine_init_args(m) {
                    Ok(a) => { exec = Some((a, tf!("Created machine {name}", name = m.name.trim()))); close = true; }
                    Err(e) => *err = e,
                }
            }
            if close { self.machine = None; }
        }

        if let Some(v) = self.viewer.as_mut() {
            let mut open = true;
            let mut reload = false;
            let width = (ctx.content_rect().width() - 48.0).clamp(300.0, 760.0);
            egui::Window::new(v.title.clone()).id(egui::Id::unique("viewer")).open(&mut open).default_size([width, 460.0]).show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if v.logs_of.is_some() {
                        if icon_button(ui, Icon::Refresh, t("Reload the logs"), true) { reload = true; }
                        toggle(ui, &mut v.follow);
                        ui.label(t("Follow"));
                    }
                    if icon_button(ui, Icon::Copy, t("Copy to the clipboard"), true) { ui.ctx().copy_text(v.text.clone()); }
                    search_box(ui, &mut v.find, egui::Id::unique("viewer-find"), t("Search…"), 180.0, p.bg);
                    let needle = v.find.to_lowercase();
                    if !needle.is_empty() { ui.label(RichText::new(match_label(v.text.lines().filter(|l| l.to_lowercase().contains(&needle)).count())).color(p.muted)); }
                });
                if v.logs_of.is_some() { ui.label(RichText::new(tf!("Only the last {n} lines are shown.", n = podman::LOG_TAIL)).size(12.0).color(p.muted)); }
                let needle = v.find.to_lowercase();
                let shown = if needle.is_empty() { v.text.clone() } else {
                    v.text.lines().filter(|l| l.to_lowercase().contains(&needle)).collect::<Vec<_>>().join("\n")
                };
                egui::Frame::new().fill(p.code).stroke(egui::Stroke::new(1.0, p.border)).corner_radius(8).inner_margin(egui::Margin::same(10)).show(ui, |ui| {
                    egui::ScrollArea::both().stick_to_bottom(v.logs_of.is_some()).auto_shrink(false).show(ui, |ui| {
                        ui.add(egui::Label::new(RichText::new(shown).monospace().size(12.5)).selectable(true));
                    });
                });
                if v.follow && v.logs_of.is_some() && v.last.elapsed() >= Duration::from_secs(2) { reload = true; }
            });
            if reload && !v.loading && let Some(id) = v.logs_of.clone() { view = Some((v.title.clone(), Some(id.clone()), vec!["logs".into(), id])); }
            if !open { self.viewer = None; }
        }

        if let Some((a, done)) = exec {
            if a.is_empty() { self.stop_wsl(ctx); } else { self.exec(ctx, a, done); }
        }
        if let Some((t, l, a)) = view { self.view(ctx, t, l, a); }
    }
}

/// "1 match" / "3 matches" next to the log search box.
fn match_label(n: usize) -> String { if n == 1 { t("1 match").into() } else { tf!("{n} matches", n = n) } }

/// One Tender at a time: the first holds this local port, a later launch asks it to show its window and quits.
const INSTANCE_PORT: u16 = 47_291;
const INSTANCE_HELLO: &[u8] = b"tender";

/// True when a running Tender answered on INSTANCE_PORT (it then shows its window).
fn other_instance_answers() -> bool {
    use std::io::Read;
    let Ok(mut s) = std::net::TcpStream::connect_timeout(&(std::net::Ipv4Addr::LOCALHOST, INSTANCE_PORT).into(), Duration::from_secs(2)) else { return false };
    let _ = s.set_read_timeout(Some(Duration::from_secs(2)));
    let mut buf = [0; INSTANCE_HELLO.len()];
    s.read_exact(&mut buf).is_ok() && buf == INSTANCE_HELLO
}

fn main() -> eframe::Result {
    let instance = match std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, INSTANCE_PORT)) {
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
    fn match_counts_read_naturally() {
        assert_eq!((match_label(0), match_label(1), match_label(3)), ("0 matches".into(), "1 match".into(), "3 matches".into()));
    }
}
