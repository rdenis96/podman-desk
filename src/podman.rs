//! Thin wrapper over the `podman` CLI. Everything returns plain `serde_json::Value`
//! so the UI reads only the fields it shows.
use crate::i18n::{t, tf};
use serde_json::Value;
use std::process::Command;

static BIN: std::sync::RwLock<String> = std::sync::RwLock::new(String::new());

/// Custom podman executable from Settings; empty means `podman` from PATH.
pub fn set_binary(path: &str) {
    *BIN.write().unwrap() = tidy(path).to_string();
}

/// A typed path without the spaces and quotes that come along when one is copied.
fn tidy(path: &str) -> &str { path.trim().trim_matches('"').trim() }

/// The container CLIs Tender can drive. Docker and nerdctl (which also covers Finch, Rancher Desktop and Lima)
/// share one output format, so they share one backend; Podman has its own JSON.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Engine { Podman, Docker, Nerdctl }

static ENGINE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

impl Engine {
    pub const ALL: [Engine; 3] = [Engine::Podman, Engine::Docker, Engine::Nerdctl];
    pub fn cli(self) -> &'static str { match self { Engine::Podman => "podman", Engine::Docker => "docker", Engine::Nerdctl => "nerdctl" } }
    pub fn label(self) -> &'static str { match self { Engine::Podman => "Podman", Engine::Docker => "Docker", Engine::Nerdctl => "nerdctl" } }
    pub fn from_name(n: &str) -> Option<Engine> { Engine::ALL.into_iter().find(|e| e.cli().eq_ignore_ascii_case(n.trim())) }
}

pub fn engine() -> Engine {
    match ENGINE.load(std::sync::atomic::Ordering::Relaxed) { 1 => Engine::Docker, 2 => Engine::Nerdctl, _ => Engine::Podman }
}

pub fn set_engine(e: Engine) {
    ENGINE.store(match e { Engine::Podman => 0, Engine::Docker => 1, Engine::Nerdctl => 2 }, std::sync::atomic::Ordering::Relaxed);
}

/// Where Homebrew and the official installers put the CLIs. A Mac app started from Finder gets a bare PATH
/// (/usr/bin:/bin...) that has none of these, so they are searched explicitly.
#[cfg(any(test, target_os = "macos"))]
const MAC_DIRS: [&str; 4] = ["/opt/homebrew/bin", "/usr/local/bin", "/opt/podman/bin", "/Applications/Docker.app/Contents/Resources/bin"];

/// Where Docker Desktop, Rancher Desktop and Podman install their CLIs on Windows. An app started before the install
/// has a PATH without them, and Docker Desktop's credential helper (needed to pull) lives only there.
#[cfg(windows)]
fn win_dirs() -> Vec<std::path::PathBuf> {
    let env = |k: &str| std::env::var_os(k).map(std::path::PathBuf::from);
    [
        env("ProgramFiles").map(|p| p.join(r"Docker\Docker\resources\bin")),
        env("ProgramFiles").map(|p| p.join(r"Rancher Desktop\resources\resources\win32\bin")),
        env("LOCALAPPDATA").map(|p| p.join(r"Programs\Podman")),
        env("ProgramFiles").map(|p| p.join(r"RedHat\Podman")),
    ].into_iter().flatten().collect()
}

fn default_bin(e: Engine) -> String {
    #[cfg(windows)]
    {
        let exe = format!("{}.exe", e.cli());
        let on_path = std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(&exe).is_file()));
        if !on_path && let Some(p) = win_dirs().into_iter().map(|d| d.join(&exe)).find(|p| p.is_file()) { return p.to_string_lossy().into(); }
    }
    #[cfg(target_os = "macos")]
    if let Some(p) = MAC_DIRS.iter().map(|d| format!("{d}/{}", e.cli())).find(|p| std::path::Path::new(p).exists()) { return p; }
    e.cli().into()
}

pub fn bin() -> String {
    let b = BIN.read().unwrap();
    if b.is_empty() { default_bin(engine()) } else { b.clone() }
}

/// Command for installing the active CLI, shown when it cannot be found.
pub fn install_hint() -> &'static str {
    match (engine(), cfg!(windows)) {
        (Engine::Podman, true) => "winget install Podman.CLI",
        (Engine::Podman, false) => "brew install podman",
        (Engine::Docker, true) => t("winget install Docker.DockerCLI, plus Docker Desktop or another engine to talk to"),
        (Engine::Docker, false) => t("brew install docker, plus Docker Desktop, Colima or OrbStack to talk to"),
        (Engine::Nerdctl, _) => t("see github.com/containerd/nerdctl, or set the path to finch or nerdctl"),
    }
}

/// `wsl -d Ubuntu -u root nerdctl`: a CLI that exists only inside a WSL distro, run through wsl.exe.
fn wsl_words(bin: &str) -> Option<Vec<&str>> {
    let w: Vec<&str> = bin.split_whitespace().collect();
    (cfg!(windows) && w.len() > 1 && (w[0].eq_ignore_ascii_case("wsl") || w[0].eq_ignore_ascii_case("wsl.exe"))).then_some(w)
}

/// The wsl.exe options of a WSL CLI command (`-d Ubuntu -u root`), without the CLI word and any separator.
fn wsl_opts<'a>(w: &[&'a str]) -> Vec<&'a str> {
    w[1..w.len() - 1].iter().copied().filter(|a| !matches!(*a, "--" | "-e" | "--exec")).collect()
}

/// The same distro as root, for package commands.
#[cfg(windows)]
fn wsl_root(w: &[&str]) -> Vec<String> {
    let mut o: Vec<String> = vec![];
    let mut skip = false;
    for a in wsl_opts(w) {
        if skip { skip = false; continue; }
        if a == "-u" || a == "--user" { skip = true; continue; }
        o.push(a.to_string());
    }
    o.extend(["-u".into(), "root".into(), "-e".into()]);
    o
}

fn base(bin: String) -> Command {
    let mut c = match wsl_words(&bin) {
        // -e runs the CLI itself: without it wsl.exe joins the arguments into one bash line, and `&&` or quotes in them break.
        Some(w) => { let mut c = Command::new("wsl.exe"); c.args(wsl_opts(&w)).arg("-e").arg(w[w.len() - 1]).env("WSL_UTF8", "1"); c } // its own errors are UTF-16 otherwise
        None => Command::new(&bin),
    };
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        // Appended, so the user's own PATH order still wins; it only fills in helpers (docker-credential-desktop) the CLI looks up.
        let mut dirs: Vec<std::path::PathBuf> = std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default();
        dirs.extend(win_dirs());
        if let Ok(p) = std::env::join_paths(dirs) { c.env("PATH", p); }
    }
    #[cfg(target_os = "macos")]
    {
        // The CLIs start helpers (vfkit, gvproxy, credential helpers) that live next to them, so give them the same PATH a terminal has.
        let path = std::env::var("PATH").unwrap_or_default();
        c.env("PATH", format!("{}:{path}", MAC_DIRS.join(":")));
    }
    c
}

/// The engine the connection was chosen for, and its name.
static CONN: std::sync::RwLock<(String, String)> = std::sync::RwLock::new((String::new(), String::new()));

/// The Docker context or Podman connection Tender talks to; empty means the engine's own default.
/// `for_engine` is the CLI it was picked for: under Auto another engine may be detected, and its commands must not get the name.
pub fn set_connection(for_engine: &str, name: &str) {
    *CONN.write().unwrap() = (for_engine.to_string(), name.to_string());
}

/// The stored connection, if it was picked for `e`.
fn conn_name(e: Engine) -> String {
    let (of, n) = CONN.read().unwrap().clone();
    if of == e.cli() { n } else { String::new() }
}

/// What goes right after the binary to aim a command at connection `name`. Nerdctl has none, so it ignores the setting.
pub fn conn_args(e: Engine, name: &str) -> Vec<String> {
    match (e, name) {
        (_, "") | (Engine::Nerdctl, _) => vec![],
        (Engine::Docker, n) => vec!["--context".into(), n.into()],
        (Engine::Podman, n) => vec!["--connection".into(), n.into()],
    }
}

/// The connection in use right now ("" for the default, and always for nerdctl).
pub fn connection() -> String {
    let n = conn_name(engine());
    if conn_args(engine(), &n).is_empty() { String::new() } else { n }
}

/// The one place an engine command is built (lists, actions, logs, the shell launcher): the connection flag goes in here.
fn engine_cmd(bin: String) -> Command {
    let mut c = base(bin);
    c.args(conn_args(engine(), &conn_name(engine())));
    c
}

fn cmd() -> Command { engine_cmd(bin()) }

/// Reads the setting, not `bin()`: that searches the whole PATH, and this runs on every frame. A CLI found there is never in WSL.
pub fn is_wsl() -> bool { wsl_words(&BIN.read().unwrap()).is_some() }

/// The distro a WSL CLI runs in: its -d argument, else the default distro as it names itself.
#[cfg(windows)]
fn wsl_distro(w: &[&str]) -> Option<String> {
    use std::os::windows::process::CommandExt;
    if let Some(i) = w.iter().position(|a| *a == "-d" || *a == "--distribution") { return w.get(i + 1).map(|s| s.to_string()); }
    let o = Command::new("wsl.exe").args(["-e", "sh", "-c", "echo $WSL_DISTRO_NAME"]).creation_flags(0x0800_0000).output().ok()?;
    let n = String::from_utf8_lossy(&o.stdout).trim().to_string();
    (!n.is_empty()).then_some(n)
}

/// wsl.exe writes its own messages in UTF-16LE (any language); text from a process inside the distro is UTF-8.
#[cfg(any(test, windows))]
fn wsl_text(b: &[u8]) -> String {
    let t = if b.len().is_multiple_of(2) && b.contains(&0) { String::from_utf16_lossy(&b.chunks(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>()) } else { String::from_utf8_lossy(b).into_owned() };
    t.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}').to_string()
}

/// Stops the WSL distro behind the CLI. Engine services stop first, so containers shut down cleanly
/// and keep their restart policy for the next start; then the distro, which also ends Tender's keep-alive.
/// `cli` is `bin` from when the user asked: the setting may name another distro by now.
#[cfg_attr(not(windows), allow(unused_variables))]
pub fn stop_wsl(cli: &str) -> Result<String, String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let w = wsl_words(cli).ok_or(t("The engine does not run in WSL"))?;
        let d = wsl_distro(&w).ok_or(t("Could not tell which WSL distro the engine runs in"))?;
        *STARTED.lock().unwrap() = None; // first, or a list read meanwhile brings the keep-alive back; the next start does
        let services = "systemctl stop docker.socket docker containerd podman.socket podman 2>/dev/null; true";
        let _ = Command::new("wsl.exe").args(["-d", &d, "-u", "root", "-e", "sh", "-c", services]).creation_flags(0x0800_0000).output();
        let o = Command::new("wsl.exe").args(["--terminate", &d]).creation_flags(0x0800_0000).output().map_err(|e| tf!("Cannot run wsl.exe: {error}", error = e))?;
        let text = wsl_text(&o.stdout);
        if o.status.success() { Ok(d) } else { Err(tf!("Could not stop WSL distro {d}: {text}", d = d, text = text)) }
    }
    #[cfg(not(windows))]
    { Err(t("WSL exists only on Windows").into()) }
}

/// A CLI inside WSL: WSL stops an idle distro, and its containers with it, so Tender starts a hidden keep-alive in it.
/// Detached on purpose: closing Tender leaves the containers running. flock keeps it to one per distro across launches.
/// Holds the CLI it was started for, its process and when that began.
#[cfg(windows)]
static STARTED: std::sync::Mutex<Option<(String, std::process::Child, std::time::Instant)>> = std::sync::Mutex::new(None);

pub fn keep_wsl_alive() { keep_alive(true) }

/// `start`: begin one for this CLI. Without it, only one that ended is brought back: `wsl --shutdown` outside Tender takes it along.
fn keep_alive(start: bool) {
    #[cfg(not(windows))]
    let _ = start;
    #[cfg(windows)]
    if let Some(w) = wsl_words(&bin()) {
        let mut started = STARTED.lock().unwrap();
        match started.as_mut().filter(|s| s.0 == bin()) {
            // Also ends when another Tender's keep-alive holds the lock, so it is tried again once a minute, not on every list.
            Some((_, p, at)) => if at.elapsed().as_secs() < 60 || matches!(p.try_wait(), Ok(None)) { return; },
            None => if !start { return; },
        }
        use std::os::windows::process::CommandExt;
        let distro = wsl_opts(&w);
        // Not `a && b || c`: a busy lock must end this one, not fall through to a second sleep.
        let keep = "if command -v flock >/dev/null; then exec flock -n /tmp/tender-keepalive.lock sleep infinity; else exec sleep infinity; fi";
        let p = Command::new("wsl.exe").args(&distro).args(["-e", "sh", "-c", keep]).creation_flags(0x0800_0000)
            .stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn();
        *started = p.ok().map(|p| (bin(), p, std::time::Instant::now()));
    }
}

/// Seconds a CLI gets to answer a probe. One in WSL gets more: a cold distro boots first.
fn patience(bin: &str) -> u64 { if wsl_words(bin).is_some() { 30 } else { 10 } }

fn works(bin: String, args: &[String]) -> bool {
    let secs = patience(&bin);
    output_within(base(bin).args(args), secs).is_ok_and(|o| o.is_some_and(|o| o.status.success()))
}

/// The probe for "reaches its engine", aimed at the connection the user picked for `e`.
fn ps_probe(e: Engine) -> Vec<String> { let mut a = conn_args(e, &conn_name(e)); a.push("ps".into()); a }

/// `docker.exe`, `/usr/local/bin/nerdctl`, `finch` (nerdctl-based) -> the engine they speak.
fn engine_of_path(p: &str) -> Option<Engine> {
    let p = wsl_words(p).and_then(|w| w.last().copied()).unwrap_or(p);
    let stem = std::path::Path::new(p).file_stem()?.to_str()?.to_ascii_lowercase();
    if stem == "finch" { Some(Engine::Nerdctl) } else { Engine::from_name(&stem) }
}

/// Picks the engine for "Auto": the one a custom path names, else the first installed CLI that can actually reach its engine, else the first installed one.
/// Also returns the command to `set_binary` when only a CLI inside WSL reached one. Changes nothing itself, so a
/// detection that the user overtook (by picking an engine) can be dropped.
pub fn detect_engine() -> (Engine, Option<String>) {
    if let Some(e) = engine_of_path(&BIN.read().unwrap()) { return (e, None); }
    let installed: Vec<Engine> = Engine::ALL.into_iter().filter(|e| works(default_bin(*e), &["--version".into()])).collect();
    if let Some(e) = installed.iter().copied().find(|e| works(default_bin(*e), &ps_probe(*e))) { return (e, None); }
    // Nothing on Windows reaches an engine: a CLI inside the default WSL distro may (Docker Engine or nerdctl installed in Ubuntu).
    #[cfg(windows)]
    if BIN.read().unwrap().is_empty() {
        for e in Engine::ALL {
            let line = format!("wsl {}", e.cli());
            if works(line.clone(), &ps_probe(e)) { return (e, Some(line)); }
        }
    }
    (installed.first().copied().unwrap_or(Engine::Podman), None)
}

/// `detect_engine`, applied at once (tests).
#[cfg(test)]
pub fn detect() -> Engine {
    let (e, bin) = detect_engine();
    if let Some(b) = bin { set_binary(&b); }
    e
}

/// The start of `not_found`'s message, in the active language: how the UI tells "no CLI at all" from "a CLI with no engine".
pub fn not_found_prefix() -> String { tf!("{cli} not found", cli = engine().cli()) }

fn not_found(e: std::io::Error) -> String { format!("{} ({e}). {}", not_found_prefix(), tf!("Install it ({hint}) or set its path in Settings", hint = install_hint())) }

fn text_of(out: std::process::Output) -> Result<String, String> {
    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if out.status.success() {
        Ok(text)
    } else {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        Err(reason_first(if err.is_empty() { &text } else { &err }))
    }
}

/// Moves the line that says why a command failed to the top, for the banner and the footer: they show only that one. The rest follows.
/// `docker run` opens with "Unable to find image 'x' locally", others with warnings. wsl.exe's own reason is its first line, before two about "error".
fn reason_first(err: &str) -> String {
    let is_reason = |l: &str| {
        let l = l.to_lowercase();
        (l.contains("error") || l.contains("level=fatal")) && !["unable to find image", "warning", "error code: wsl", "if this error"].iter().any(|w| l.starts_with(w)) && !l.contains("level=warning")
    };
    let mut lines: Vec<&str> = err.lines().collect();
    match lines.iter().rposition(|l| is_reason(l)) {
        Some(i) if !is_reason(lines[0]) => { let l = lines.remove(i).trim(); lines.insert(0, l); lines.join("\n") }
        _ => err.into(),
    }
}

/// The engine command for `args`, aimed at the binary and connection in use now: a switch right after cannot redirect it.
pub fn command(args: &[String]) -> Command { let mut c = cmd(); c.args(args); c }

pub fn run(args: &[&str]) -> Result<String, String> { run_cmd(command(&args.iter().map(|a| a.to_string()).collect::<Vec<_>>()), args.first().copied()) }

/// Runs a `command`; `verb` is its first argument.
pub fn run_cmd(mut c: Command, verb: Option<&str>) -> Result<String, String> {
    let mut out = c.output().map_err(not_found)?;
    // `volume prune` needs -a to take named volumes too (Docker 23, nerdctl 2, Podman 6). Older ones refuse the flag and take them anyway.
    if verb == Some("volume") && !out.status.success() && c.get_args().any(|a| a == "-a") {
        let err = String::from_utf8_lossy(&out.stderr).to_lowercase();
        if err.contains("unknown") && err.contains("flag") || err.contains("requires api version") {
            out = base(c.get_program().to_string_lossy().into()).args(c.get_args().filter(|a| *a != "-a")).output().map_err(not_found)?;
        }
    }
    // nerdctl and Podman exit 0 when `rm -f` removed nothing (nerdctl puts its error on stderr only); every engine prints what it did remove.
    if verb == Some("rm") && out.status.success() && String::from_utf8_lossy(&out.stdout).trim().is_empty() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(if err.is_empty() { t("Nothing was removed: the container is already gone").into() } else { err });
    }
    text_of(out)
}

/// What `path --version` prints (empty: the CLI found automatically), for Settings > Test. Changes nothing.
pub fn test_cli(path: &str) -> Result<String, String> {
    let in_wsl = format!("wsl {}", engine().cli()); // what `detect_engine` falls back to
    let bin = match tidy(path) {
        "" if *BIN.read().unwrap() == in_wsl => in_wsl,
        "" => default_bin(engine()),
        p => p.to_string(),
    };
    let secs = patience(&bin);
    match output_within(base(bin.clone()).arg("--version"), secs) {
        Ok(Some(out)) => text_of(out),
        Ok(None) => Err(tf!("{cli} did not answer within {secs} s", cli = bin, secs = secs)),
        Err(e) => Err(tf!("Cannot run {path}: {error}", path = bin, error = e)),
    }
}

/// `output()` that gives up after `secs`: the child is killed and None returned. The pipes are drained on threads so a full one cannot stall it.
/// Those are never joined: a process the CLI left behind can hold a pipe open, and then its thread ends with that process.
fn output_within(c: &mut Command, secs: u64) -> std::io::Result<Option<std::process::Output>> {
    use std::io::Read;
    use std::process::Stdio;
    let mut p = c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
    fn drain(r: Option<impl Read + Send + 'static>) -> (std::thread::JoinHandle<()>, std::sync::Arc<std::sync::Mutex<Vec<u8>>>) {
        let all = std::sync::Arc::new(std::sync::Mutex::new(vec![]));
        let to = all.clone();
        (std::thread::spawn(move || {
            let mut b = [0u8; 8192];
            if let Some(mut r) = r { while let Ok(n @ 1..) = r.read(&mut b) { to.lock().unwrap().extend_from_slice(&b[..n]); } }
        }), all)
    }
    let (o, e) = (drain(p.stdout.take()), drain(p.stderr.take()));
    let end = std::time::Instant::now() + std::time::Duration::from_secs(secs);
    let status = loop {
        if let Some(s) = p.try_wait()? { break s; }
        if std::time::Instant::now() >= end { let _ = p.kill(); let _ = p.wait(); return Ok(None); }
        std::thread::sleep(std::time::Duration::from_millis(25));
    };
    let end = std::time::Instant::now() + std::time::Duration::from_secs(1);
    while !(o.0.is_finished() && e.0.is_finished()) && std::time::Instant::now() < end { std::thread::sleep(std::time::Duration::from_millis(2)); }
    let all = |b: &std::sync::Mutex<Vec<u8>>| std::mem::take(&mut *b.lock().unwrap());
    Ok(Some(std::process::Output { status, stdout: all(&o.1), stderr: all(&e.1) }))
}

/// `output_within` for the engine's CLI, with a missing CLI and a timeout as text.
fn within(c: &mut Command, secs: u64) -> Result<std::process::Output, String> {
    output_within(c, secs).map_err(not_found)?.ok_or_else(|| tf!("{cli} did not answer within {secs} s", cli = engine().cli(), secs = secs))
}

/// `run` for read-only queries (lists, stats, version): a stuck engine becomes an error instead of a refresh that never ends.
/// Not for user actions: pull or machine init can legitimately take minutes.
pub fn run_within(args: &[&str], secs: u64) -> Result<String, String> { within(cmd().args(args), secs).and_then(text_of) }

/// How long a list or stats query may take.
const QUERY_SECS: u64 = 30;
pub fn query(args: &[&str]) -> Result<String, String> { run_within(args, QUERY_SECS) }

/// `query` for a command that prints what it found even when it fails over the rest (`network inspect A GONE`).
pub fn query_partial(args: &[&str]) -> Result<String, String> { within(cmd().args(args), QUERY_SECS).map(|o| String::from_utf8_lossy(&o.stdout).into_owned()) }

/// A Docker context or a Podman connection, as Settings lists them. `default` is the one the engine uses when nothing is passed.
/// `host` is the machine it leads to, empty for this one.
pub struct Conn { pub name: String, pub default: bool, pub host: String }

/// This machine: `localhost`, loopback, or a port bound to every address.
fn is_local(host: &str) -> bool { host.is_empty() || host.eq_ignore_ascii_case("localhost") || host.parse::<std::net::IpAddr>().is_ok_and(|i| i.is_loopback() || i.is_unspecified()) }

/// "ssh://me@10.0.0.5:22/run/podman.sock", "tcp://[fd00::5]:2375" -> the host. A socket, a pipe or a loopback address -> "".
fn remote_host(uri: &str) -> String {
    let Some(("ssh" | "tcp" | "http" | "https", rest)) = uri.split_once("://") else { return String::new() };
    let host = rest.split('/').next().unwrap_or("").rsplit('@').next().unwrap_or("");
    let host = match host.strip_prefix('[') { Some(v6) => v6.split(']').next(), None => host.split(':').next() }.unwrap_or("");
    if is_local(host) { String::new() } else { host.to_string() }
}

/// Names the engine, CLI and connection in use, for what is learned once about each.
fn target() -> String { format!("{} {} {}", engine().cli(), bin(), connection()) }

/// The number of cores the engine has, and the `target` that said so.
static CORES: std::sync::RwLock<(String, u64)> = std::sync::RwLock::new((String::new(), 0));

/// The engine's cores, 0 when it does not say. Asks it the first time, so never on the UI thread.
/// shortcut: read once per target, ask again on a reconnect if engines that change size while Tender runs become common.
pub fn cores() -> u64 {
    let key = target();
    if let (k, n) = &*CORES.read().unwrap() && *k == key { return *n; }
    let n = json(&["info", "--format", "json"]).ok().and_then(|i| i["host"]["cpus"].as_u64()).unwrap_or(0);
    *CORES.write().unwrap() = (key, n);
    n
}

/// The machine behind the active connection, for port links ("" for this one), and the `target` it was looked up for.
static REMOTE: std::sync::RwLock<(String, String)> = std::sync::RwLock::new((String::new(), String::new()));

/// Fills REMOTE once per connection. Called with the container list, so never on the UI thread.
fn learn_remote() {
    let name = connection();
    let key = target();
    if REMOTE.read().unwrap().0 == key { return; }
    let host = connections().unwrap_or_default().into_iter().find(|c| if name.is_empty() { c.default } else { c.name == name }).map(|c| c.host);
    *REMOTE.write().unwrap() = (key, host.unwrap_or_default());
}

/// Docker prints one JSON object per line (`Current`, `DockerEndpoint`), Podman an array (`Default`, `URI`).
pub fn parse_connections(text: &str) -> Vec<Conn> {
    let rows: Vec<Value> = match serde_json::from_str::<Value>(text.trim()) {
        Ok(Value::Array(a)) => a,
        _ => text.lines().filter_map(|l| serde_json::from_str(l.trim()).ok()).collect(),
    };
    rows.iter().filter(|r| !s(r, "Name").is_empty())
        .map(|r| Conn { name: s(r, "Name").to_string(), default: r["Current"].as_bool().or(r["Default"].as_bool()).unwrap_or(false), host: remote_host(match s(r, "DockerEndpoint") { "" => s(r, "URI"), e => e }) }).collect()
}

/// Lists the engine's contexts / connections. Run without the connection flag: it is the list the flag is chosen from.
pub fn connections() -> Result<Vec<Conn>, String> {
    let args: &[&str] = match engine() {
        Engine::Docker => &["context", "ls", "--format", "{{json .}}"],
        Engine::Podman => &["system", "connection", "ls", "--format", "json"],
        Engine::Nerdctl => return Ok(vec![]),
    };
    within(base(bin()).args(args), 10).and_then(text_of).map(|t| parse_connections(&t))
}

/// Volume name -> (size in bytes, containers using it).
pub type Usage = std::collections::HashMap<String, (u64, u64)>;

/// `system df -v` as JSON. Docker and nerdctl: Name, Links and Size as text ("3MB"). Newer Podman: VolumeName, Links and Size as numbers.
fn usage_json(text: &str) -> Usage {
    let v: Value = serde_json::from_str(text.trim()).unwrap_or(Value::Null);
    v["Volumes"].as_array().map(|a| a.iter().filter_map(|r| {
        let name = r["Name"].as_str().or(r["VolumeName"].as_str())?;
        let size = match &r["Size"] { Value::Number(n) => n.as_u64()?, Value::String(t) if !t.trim().eq_ignore_ascii_case("n/a") => parse_bytes(t), _ => return None };
        let links = match &r["Links"] { Value::Number(n) => n.as_u64(), Value::String(t) => t.trim().parse().ok(), _ => None };
        Some((name.to_string(), (size, links.unwrap_or(0))))
    }).collect()).unwrap_or_default()
}

/// Podman 5.8's text report: after "Local Volumes space usage:" and a header line come rows of name, links and a human size.
fn usage_text(text: &str) -> Usage {
    let mut lines = text.lines().skip_while(|l| l.trim() != "Local Volumes space usage:").skip(1).skip_while(|l| l.trim().is_empty()).skip(1);
    let mut out = Usage::new();
    while let Some(w) = lines.next().map(|l| l.split_whitespace().collect::<Vec<_>>()).filter(|w| !w.is_empty()) {
        if let [name, links, size, ..] = w[..] { out.insert(name.to_string(), (parse_bytes(size), links.parse().unwrap_or(0))); }
    }
    out
}

/// One `system df -v` for every volume's size. Any failure gives an empty map: the list then simply shows no sizes.
fn volume_usage() -> Usage {
    let df = |a: &[&str]| query(a).ok();
    let found = if engine() == Engine::Podman {
        // The text report, which every release prints: 5.8 runs the whole (slow) df before rejecting --format with -v.
        df(&["system", "df", "-v"]).map(|t| usage_text(&t))
    } else {
        df(&["system", "df", "-v", "--format", "{{json .}}"]).map(|t| usage_json(&t))
    };
    found.unwrap_or_default()
}

/// Writes UsedSize and UsedBy into each volume row that has a usage entry.
fn add_usage(rows: &mut Value, usage: &Usage) {
    for r in rows.as_array_mut().into_iter().flatten() {
        if let Some((size, links)) = usage.get(s(r, "Name")).copied() { r["UsedSize"] = size.into(); r["UsedBy"] = links.into(); }
    }
}

/// The usage a volume list already carries (the sizes are not re-read on every poll, only on load, switch and Refresh).
fn usage_of(rows: &Value) -> Usage {
    rows.as_array().into_iter().flatten().filter_map(|r| Some((s(r, "Name").to_string(), (r["UsedSize"].as_u64()?, r["UsedBy"].as_u64()?)))).collect()
}

/// A volume list with sizes: freshly read, or carried over from `previous` when that is given.
pub fn volumes_with_usage(mut rows: Value, previous: Option<&Value>) -> Value {
    let usage = previous.map_or_else(volume_usage, usage_of);
    add_usage(&mut rows, &usage);
    rows
}

/// Podman's own `--format json` for Podman; Docker and nerdctl are asked in their format and translated to the same shapes.
pub fn json(args: &[&str]) -> Result<Value, String> {
    keep_alive(false);
    if args.first() == Some(&"ps") { learn_remote(); }
    if engine() != Engine::Podman { return crate::docker::query(args); }
    let text = query(args)?;
    if text.is_empty() {
        return Ok(Value::Array(vec![]));
    }
    let mut v: Value = serde_json::from_str(&text).map_err(|e| tf!("bad JSON from {cli}: {error}", cli = engine().cli(), error = e))?;
    match (args, v.as_array_mut()) {
        // A pod's infra container is part of the pod: Podman refuses to remove it on its own. The others carry its id, for `with_infra`.
        (["ps", ..], Some(rows)) => {
            let infra: Vec<(String, String)> = rows.iter().filter(|c| c["IsInfra"] == true && can_stop(s(c, "State"))).map(|c| (s(c, "Pod").into(), s(c, "Id").into())).collect();
            rows.retain(|c| c["IsInfra"] != true);
            for c in rows { if let Some((_, id)) = infra.iter().find(|i| i.0 == s(c, "Pod")) { c["InfraId"] = id.clone().into(); } }
        }
        (["system", "df", ..], Some(rows)) => for r in rows { r["Reclaimable"] = size_text(s(r, "Reclaimable")).into(); },
        _ => {}
    }
    Ok(v)
}

/// "2026-12-19T18:40:07.081Z hello" -> the timestamp `logs -t` puts first, and the line itself.
fn stamped(l: &str) -> Option<(&str, &str)> {
    let (stamp, line) = l.split_once(' ').unwrap_or((l, ""));
    let b = stamp.as_bytes();
    let shape = |(i, c): (usize, &u8)| match i { 4 | 7 => *c == b'-', 10 => *c == b'T', 13 | 16 => *c == b':', _ => c.is_ascii_digit() };
    let zone = b.last() == Some(&b'Z') || b.len() > 25 && b[b.len() - 3] == b':';
    (b.len() > 19 && zone && b[..19].iter().enumerate().all(shape)).then_some((stamp, line))
}

/// Interleaves the two streams by their `-t` timestamps (same offset on every line, so text order works).
/// A line without one (a warning of nerdctl's own) stays behind the line it followed.
pub fn merge_logs(out: &str, err: &str) -> String {
    // nerdctl drops trailing zeros (".97Z" for ".970Z"), so the fraction is padded to 9 digits before comparing as text.
    let key = |stamp: &str| {
        let (secs, after) = stamp.split_at(19);
        let (frac, tail) = match after.strip_prefix('.') {
            Some(f) => f.split_at(f.find(|c: char| !c.is_ascii_digit()).unwrap_or(f.len())),
            None => ("", after),
        };
        format!("{secs}.{frac:0<9}{tail}")
    };
    let mut lines: Vec<(String, &str)> = vec![];
    for text in [out, err] {
        let mut last = String::new();
        for l in text.lines() {
            if let Some((stamp, _)) = stamped(l) { last = key(stamp); }
            lines.push((last.clone(), l));
        }
    }
    lines.sort_by(|a, b| a.0.cmp(&b.0)); // stable: equal stamps keep stdout before stderr
    lines.into_iter().map(|l| l.1).collect::<Vec<_>>().join("\n")
}

/// A line of program output without terminal control: colours, titles, links and cursor moves go, and of a progress bar
/// redrawn with carriage returns only the last state stays.
fn clean(line: &str) -> std::borrow::Cow<'_, str> {
    if !line.contains(|c: char| c.is_control() && c != '\t') { return line.into(); }
    let mut out = String::with_capacity(line.len());
    let mut it = line.chars().peekable();
    while let Some(c) = it.next() {
        if c != '\x1b' {
            if !c.is_control() || c == '\t' || c == '\r' { out.push(c); }
            continue;
        }
        match it.next_if(|c| !c.is_control()) {
            // CSI: parameters, then one final character.
            Some('[') => { while it.next_if(|c| (' '..='?').contains(c)).is_some() {} it.next_if(|c| ('@'..='~').contains(c)); }
            // OSC and the other strings run to BEL or ESC \; the ESC is left for the loop, which drops it with its \.
            Some(']' | 'P' | 'X' | '^' | '_') => while it.next_if(|c| !matches!(c, '\x07' | '\x1b')).is_some() {},
            // Such as the character set in ESC ( B.
            Some(' '..='/') => { while it.next_if(|c| (' '..='/').contains(c)).is_some() {} it.next_if(|c| !c.is_control()); }
            _ => {}
        }
    }
    out.rsplit('\r').find(|s| !s.trim().is_empty()).unwrap_or("").to_string().into()
}

/// How many trailing lines of a container's log are fetched: at first, and after "Load more".
pub const LOG_TAILS: [usize; 2] = [500, 5000];

/// Container logs, the last `tail` lines, stdout and stderr in the order they were written. Every line starts with its timestamp.
pub fn logs(id: &str, tail: usize) -> Result<String, String> {
    let out = within(cmd().args(["logs", "--tail", &tail.to_string(), "-t", id]), QUERY_SECS)?;
    let t = merge_logs(&String::from_utf8_lossy(&out.stdout), &String::from_utf8_lossy(&out.stderr));
    if out.status.success() { Ok(t) } else { Err(t) }
}

/// The text of `logs` as the log window shows it: each line cleaned, with a short timestamp ("2026-12-22 11:33:53", as the engine gave it) or none.
pub fn log_view(text: &str, stamps: bool) -> String {
    let mut out = String::with_capacity(text.len());
    for (i, l) in text.lines().enumerate() {
        if i > 0 { out.push('\n'); }
        let (stamp, line) = stamped(l).unwrap_or(("", l));
        if stamps && !stamp.is_empty() { for part in [&stamp[..10], " ", &stamp[11..19], " "] { out.push_str(part); } }
        out.push_str(&clean(line));
    }
    out
}

/// Pulls an image; `on_line` gets its progress. Setting `stop` cancels it, which is reported as an error.
/// Killing the CLI is enough: the engine drops a pull nobody waits for, and a CLI in WSL ends with its wsl.exe.
pub fn pull(image: &str, stop: &std::sync::atomic::AtomicBool, on_line: impl FnMut(String)) -> Result<String, String> {
    if image.starts_with('-') { return Err(t("An image name cannot start with -").into()); } // the CLI would take it as an option
    let (code, out, err) = stream(command(&["pull".into(), image.into()]), stop, on_line).map_err(not_found)?;
    match code {
        Some(0) => Ok(out),
        _ if stop.load(std::sync::atomic::Ordering::Relaxed) => Err(t("Cancelled").into()),
        _ => Err(reason_first(if err.is_empty() { &out } else { &err }.trim())),
    }
}

/// "1.5 GB" out of the "Total reclaimed space: 1.624GB" that ends a prune ("Total:" for the build cache). None when nothing was freed or it does not say.
pub fn reclaimed(out: &str) -> Option<String> {
    let size = out.lines().rev().find_map(|l| l.strip_prefix("Total reclaimed space:").or(l.strip_prefix("Total:")))?;
    Some(parse_bytes(size)).filter(|b| *b > 0).map(human_size)
}

/// What each container state allows. Every engine refuses `start` on a paused container; on a restarting one it does nothing.
pub fn can_stop(state: &str) -> bool { matches!(state, "running" | "restarting" | "stopping") }
pub fn can_resume(state: &str) -> bool { state == "paused" }

/// The ids a `stop` is about to get, plus the infra container of every pod they leave with nothing up. The list hides those
/// containers, and one that stays behind keeps the ports of its pod taken.
pub fn with_infra(list: Option<&Value>, mut stop: Vec<String>) -> Vec<String> {
    let rows: Vec<&Value> = list.and_then(Value::as_array).into_iter().flatten().filter(|c| !s(c, "InfraId").is_empty()).collect();
    let going = |c: &Value| stop.iter().any(|id| id == s(c, "Id"));
    let up = |c: &Value| can_stop(s(c, "State")) || can_resume(s(c, "State"));
    let mut infra: Vec<String> = rows.iter().filter(|c| going(c)).map(|c| s(c, "InfraId").to_string())
        .filter(|i| !rows.iter().any(|c| s(c, "InfraId") == i && up(c) && !going(c))).collect();
    infra.sort();
    infra.dedup();
    stop.append(&mut infra);
    stop
}
pub fn can_start(state: &str) -> bool { !can_stop(state) && !can_resume(state) && !matches!(state, "removing" | "dead") }

/// "healthy", "unhealthy" or "starting", for a running container with a health check. Every engine that has them puts it at the end of
/// Status: "Up 5 minutes (healthy)", with "(health: starting)" in Docker and "(starting)" in Podman. nerdctl never shows it.
pub fn health(c: &Value) -> Option<&'static str> {
    let (_, h) = s(c, "Status").strip_prefix("Up ")?.rsplit_once('(')?;
    ["healthy", "unhealthy", "starting"].into_iter().find(|x| h.trim_start_matches("health: ").trim_end_matches(')') == *x)
}

/// Opens an interactive shell (bash if the image has it, else sh) in a new console window.
/// A quick probe first, so a container without a shell or not running gives a readable error instead of a window that flashes shut.
pub fn open_shell(id: &str) -> Result<(), String> {
    run_within(&["exec", id, "sh", "-c", "true"], 15).map_err(|e| tf!("Cannot open a shell: {error}", error = e))?;
    #[cfg(target_os = "macos")]
    { mac_terminal(&shell_line(&bin(), &conn_args(engine(), &conn_name(engine())), id)) }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let mut c = engine_cmd(bin());
        c.args(["exec", "-it", id, "sh", "-c", SHELL_PICK]);
        c.creation_flags(0x0000_0010); // CREATE_NEW_CONSOLE; no cmd.exe, so paths with spaces are fine
        c.spawn().map(|_| ()).map_err(|e| tf!("Cannot start {cli}: {error}", cli = engine().cli(), error = e))
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    { Err(t("Opening a shell is supported on Windows and macOS only").into()) }
}

const SHELL_PICK: &str = "command -v bash >/dev/null 2>&1 && exec bash || exec sh";

/// 'text' for a POSIX shell, with embedded quotes handled.
#[cfg(any(test, target_os = "macos"))]
fn sh_quote(s: &str) -> String { format!("'{}'", s.replace('\'', "'\\''")) }

#[cfg(any(test, target_os = "macos"))]
fn shell_line(bin: &str, conn: &[String], id: &str) -> String {
    let conn: String = conn.iter().map(|a| format!("{} ", sh_quote(a))).collect();
    format!("{} {conn}exec -it {} sh -c {}", sh_quote(bin), sh_quote(id), sh_quote(SHELL_PICK))
}

/// AppleScript that opens a new Terminal window running `line`.
#[cfg(any(test, target_os = "macos"))]
fn terminal_script(line: &str) -> String {
    let esc = line.replace('\\', "\\\\").replace('"', "\\\"");
    format!("tell application \"Terminal\"\nactivate\ndo script \"{esc}\"\nend tell")
}

/// Runs a shell command line in a new Terminal window so progress and errors stay visible.
#[cfg(target_os = "macos")]
fn mac_terminal(line: &str) -> Result<(), String> {
    Command::new("osascript").args(["-e", &terminal_script(line)]).spawn().map(|_| ()).map_err(|e| tf!("Cannot open Terminal: {error}", error = e))
}

// ---- small JSON readers used by the UI ----
pub fn s<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k).and_then(Value::as_str).unwrap_or("")
}

pub fn first_name(v: &Value) -> String {
    v.get("Names")
        .and_then(|n| n.as_array())
        .and_then(|a| a.first())
        .and_then(Value::as_str)
        .unwrap_or("<none>")
        .to_string()
}

/// The host part of a link to a port bound to `ip`: that address, or for one bound to this machine or to every address the engine's own host.
fn port_host(ip: &str, remote: &str) -> String {
    let ip = ip.trim_matches(['[', ']']);
    match if is_local(ip) { remote } else { ip } {
        "" => "localhost".into(),
        h if h.contains(':') => format!("[{h}]"),
        h => h.into(),
    }
}

/// Each published port as (text like "18090-18092:80-82", address to open in a browser). Only tcp ports get one; for a range it is the first port's.
pub fn port_items(v: &Value) -> Vec<(String, Option<String>)> {
    let list = v.get("Ports").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]);
    list.iter()
        .map(|p| {
            let g = |k| p.get(k).and_then(Value::as_u64).unwrap_or(0);
            let r = g("range").max(1);
            let span = |x: u64| if r > 1 { format!("{x}-{}", x + r - 1) } else { x.to_string() };
            let (proto, tcp) = match p.get("protocol").and_then(Value::as_str) { None | Some("" | "tcp") => (String::new(), true), Some(x) => (format!("/{x}"), false) };
            (format!("{}:{}{proto}", span(g("host_port")), span(g("container_port"))), (tcp && g("host_port") > 0).then(|| format!("http://{}:{}", port_host(s(p, "host_ip"), &REMOTE.read().unwrap().1), g("host_port"))).filter(|u| url_ok(u)))
        })
        .collect()
}

pub fn ports(v: &Value) -> String {
    port_items(v).into_iter().map(|p| p.0).collect::<Vec<_>>().join(", ")
}

pub struct NewMachine { pub name: String, pub cpus: u32, pub mem_mb: u32, pub disk_gb: u32, pub rootful: bool, pub start: bool }

/// Arguments for `podman machine init`. The name goes straight to the CLI, so it is limited to safe characters.
pub fn machine_init_args(m: &NewMachine) -> Result<Vec<String>, String> {
    let name = m.name.trim();
    if name.is_empty() { return Err(t("Give the machine a name").into()); }
    if !name.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c)) || name.starts_with('-') {
        return Err(t("Use letters, digits, - _ . only (not starting with -)").into());
    }
    if m.cpus == 0 || m.mem_mb < 512 || m.disk_gb == 0 { return Err(t("Need at least 1 CPU, 512 MB memory and 1 GB disk").into()); }
    let mut a: Vec<String> = ["machine", "init", "--cpus"].map(String::from).into();
    a.extend([m.cpus.to_string(), "--memory".into(), m.mem_mb.to_string(), "--disk-size".into(), m.disk_gb.to_string()]);
    if m.rootful { a.push("--rootful".into()); }
    if m.start { a.push("--now".into()); }
    a.push(name.to_string());
    Ok(a)
}

/// "podman version 6.2.1" or "v6.3.0" -> (6, 2, 1). Pre-release suffixes are ignored.
pub fn parse_version(t: &str) -> Option<(u32, u32, u32)> {
    let start = t.find(|c: char| c.is_ascii_digit())?;
    let mut it = t[start..].split(|c: char| !c.is_ascii_digit()).filter(|p| !p.is_empty()).map(|p| p.parse::<u32>().ok());
    Some((it.next()??, it.next()??, it.next().flatten().unwrap_or(0)))
}

pub struct Update { pub current: String, pub latest: String, pub url: String, pub newer: bool }

/// Where each CLI publishes releases.
fn release_repo(e: Engine) -> &'static str {
    match e { Engine::Podman => "containers/podman", Engine::Docker => "moby/moby", Engine::Nerdctl => "containerd/nerdctl" }
}

/// Compares `<cli> --version` with the latest GitHub release (curl ships with Windows 10+ and macOS).
/// Only the release endpoint is contacted; nothing about the machine or containers is sent.
/// For a CLI inside WSL: finds the package that owns it (dpkg or rpm) and checks or upgrades it with apt or dnf.
/// `check` prints "package installed candidate". Exit 3: CLI not found, 4: not from a package, 5: no known package manager.
#[cfg(windows)]
const WSL_PKG: &str = r#"b=$(command -v $2) || exit 3
f=$(readlink -f $b)
if command -v dpkg-query >/dev/null; then
  p=$(dpkg -S $f 2>/dev/null | head -n1 | cut -d: -f1); [ -n "$p" ] || exit 4
  if [ $1 = up ]; then DEBIAN_FRONTEND=noninteractive apt-get install -y -q --only-upgrade $p; exit; fi
  apt-get update -qq >/dev/null 2>&1
  echo $p $(dpkg-query -W -f='${Version}' $p) $(apt-cache policy $p | awk '/Candidate:/{print $2}')
elif command -v rpm >/dev/null; then
  p=$(rpm -qf --qf '%{NAME}' $f 2>/dev/null) || exit 4
  if [ $1 = up ]; then dnf -y -q upgrade $p; exit; fi
  c=$(rpm -q --qf '%{VERSION}-%{RELEASE}' $p); n=$(dnf -q check-update $p 2>/dev/null | awk 'NF==3{print $2}' | head -n1)
  echo $p $c ${n:-$c}
else exit 5; fi"#;

#[cfg(windows)]
fn wsl_pkg(action: &str, on_line: impl FnMut(String)) -> Result<String, String> {
    let b = bin();
    let w = wsl_words(&b).ok_or(t("not a WSL CLI"))?;
    let mut c = base("wsl.exe".into());
    c.args(wsl_root(&w)).args(["sh", "-c", WSL_PKG, "sh", action, w[w.len() - 1]]);
    let (code, out, err) = stream(c, &false.into(), on_line).map_err(|e| e.to_string())?;
    match code {
        Some(0) => Ok(out.trim().to_string()),
        Some(4) => Err(tf!("{cli} was not installed from a package, so Tender cannot update it", cli = w[w.len() - 1])),
        Some(3 | 5) => Err(t("no package manager Tender knows (apt, dnf) for this CLI").into()),
        _ => Err(last_lines(&format!("{out}\n{err}"))),
    }
}

/// Runs a command and hands its output to on_line as it comes, both pipes together, so the user sees progress: the newest line,
/// at most 10 times a second (nerdctl redraws a whole table that often). Progress bars redraw with carriage returns, so those end a line too.
/// Setting `stop` kills it. Returns exit code, stdout and stderr.
fn stream(mut c: Command, stop: &std::sync::atomic::AtomicBool, mut on_line: impl FnMut(String)) -> std::io::Result<(Option<i32>, String, String)> {
    use std::io::Read;
    use std::process::Stdio;
    use std::sync::mpsc;
    const TICK: std::time::Duration = std::time::Duration::from_millis(100);
    let mut p = c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
    fn send_lines(mut r: impl Read, i: usize, tx: mpsc::Sender<(usize, Vec<u8>)>) {
        let (mut line, mut buf) = (vec![], [0u8; 4096]);
        while let Ok(n @ 1..) = r.read(&mut buf) {
            for &b in &buf[..n] {
                if b != b'\n' && b != b'\r' { line.push(b); } else if tx.send((i, std::mem::take(&mut line))).is_err() { return; }
            }
        }
        let _ = tx.send((i, line));
    }
    let (tx, rx) = mpsc::channel();
    if let (Some(o), Some(e)) = (p.stdout.take(), p.stderr.take()) {
        let tx2 = tx.clone();
        std::thread::spawn(move || send_lines(o, 0, tx));
        std::thread::spawn(move || send_lines(e, 1, tx2));
    }
    let (mut text, mut next, mut shown, mut at) = ([String::new(), String::new()], None, String::new(), None::<std::time::Instant>);
    loop {
        match rx.recv_timeout(TICK) {
            Ok((i, line)) => {
                let l = clean(&String::from_utf8_lossy(&line)).trim().to_string();
                if l.chars().count() > 1 { text[i].push_str(&l); text[i].push('\n'); next = Some(l); } // skips winget's one-character spinner
            }
            // Ended and silent: a process it left behind can hold the pipes open.
            Err(mpsc::RecvTimeoutError::Timeout) => if p.try_wait()?.is_some() { break; },
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
        if stop.load(std::sync::atomic::Ordering::Relaxed) { let _ = p.kill(); next = None; break; }
        if at.is_none_or(|t| t.elapsed() >= TICK) && let Some(l) = next.take().filter(|l| *l != shown) { on_line(l.clone()); (shown, at) = (l, Some(std::time::Instant::now())); }
    }
    if let Some(l) = next.filter(|l| *l != shown) { on_line(l); }
    let [out, err] = text;
    Ok((p.wait()?.code(), out, err))
}

/// "docker.io 29.1.3-0ubuntu3 29.1.4-0ubuntu1" -> an Update; same versions mean nothing newer.
fn pkg_update(line: &str) -> Option<Update> {
    let mut it = line.split_whitespace();
    let (_, cur, new) = (it.next()?, it.next()?, it.next()?);
    Some(Update { current: cur.into(), latest: new.into(), url: String::new(), newer: cur != new && new != "(none)" })
}

/// The end of a long tool output, where the error usually is.
fn last_lines(t: &str) -> String {
    let l: Vec<&str> = t.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    l[l.len().saturating_sub(3)..].join("\n")
}

/// Inside WSL the distro's own package is what can be installed, so its version is the one compared, not GitHub's.
pub fn check_update() -> Result<Update, String> {
    #[cfg(windows)]
    if is_wsl() { return wsl_pkg("check", |_| {}).and_then(|l| pkg_update(&l).ok_or_else(|| "unexpected package manager output".into())); }
    latest_release(release_repo(engine()), &query(&["--version"])?)
}

/// curl, without a console window on Windows (curl ships with Windows 10+ and macOS).
pub fn curl() -> Command {
    let mut c = Command::new(if cfg!(windows) { "curl.exe" } else { "curl" });
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000);
    }
    c.args(["--proto", "=https", "--tlsv1.2"]);
    c
}

/// Compares `current` (any text holding a version) with the latest GitHub release of `repo`.
pub fn latest_release(repo: &str, current: &str) -> Result<Update, String> {
    let out = curl()
        .args(["-sL", "-m", "10", "-H", "User-Agent: tender", &format!("https://api.github.com/repos/{repo}/releases/latest")])
        .output()
        .map_err(|e| format!("update check needs curl: {e}"))?;
    let v: Value = serde_json::from_slice(&out.stdout).map_err(|_| "could not reach GitHub to check for updates".to_string())?;
    let tag = v.get("tag_name").and_then(Value::as_str).ok_or("GitHub did not return a release (rate limited or offline)")?;
    let (cur, new) = (parse_version(current).ok_or("unknown version")?, parse_version(tag).ok_or("unknown release tag")?);
    Ok(Update {
        current: format!("{}.{}.{}", cur.0, cur.1, cur.2),
        latest: format!("{}.{}.{}", new.0, new.1, new.2),
        url: s(&v, "html_url").to_string(),
        newer: new > cur,
    })
}

/// A host a port link may lead to: this machine, an IP address, or the remote engine's own host if that is a plain name.
fn host_ok(h: &str) -> bool {
    match h.strip_prefix('[').and_then(|h| h.strip_suffix(']')) {
        Some(v6) => v6.parse::<std::net::Ipv6Addr>().is_ok(),
        None => h == "localhost" || h.parse::<std::net::Ipv4Addr>().is_ok() || h == REMOTE.read().unwrap().1 && !h.is_empty() && h.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-'),
    }
}

/// Only GitHub release pages and the engine's own published ports (http://<host>:<port>) may be opened.
fn url_ok(url: &str) -> bool {
    let port = url.strip_prefix("http://").and_then(|r| r.rsplit_once(':')).is_some_and(|(h, p)| host_ok(h) && (1..=5).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_digit()));
    (port || url.starts_with("https://github.com/")) && !url.contains(|c: char| c.is_whitespace() || "&|^<>\"%".contains(c))
}

/// Opens a link in the default browser; see `url_ok` for what is allowed (on Windows the URL goes through cmd).
pub fn open_url(url: &str) {
    if !url_ok(url) { return; }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = Command::new("cmd").args(["/c", "start", "", url]).creation_flags(0x0800_0000).spawn(); // CREATE_NO_WINDOW
    }
    #[cfg(target_os = "macos")]
    let _ = Command::new("open").arg(url).spawn();
    #[cfg(not(any(windows, target_os = "macos")))]
    let _ = Command::new("xdg-open").arg(url).spawn();
}

/// Whether Update can do the whole job by itself; without that the banner offers only the release notes.
pub fn can_upgrade() -> bool { is_wsl() || !(cfg!(windows) && engine() == Engine::Nerdctl) }

/// What the Update button does, for its tooltip.
pub fn upgrade_hint() -> String {
    if is_wsl() { return t("Upgrades its package inside WSL, in the background").into(); }
    if cfg!(windows) { t("Runs winget upgrade in the background").into() } else { tf!("Runs brew upgrade {cli} in the background", cli = engine().cli()) }
}

/// Upgrades the CLI with no window: apt or dnf inside WSL, winget on Windows, Homebrew on macOS.
/// Docker Desktop and similar apps update from their own menu; this only moves the CLI.
/// on_line gets each line of the tool's output while it runs.
pub fn upgrade_cli(on_line: impl FnMut(String)) -> Result<String, String> {
    let e = engine();
    #[cfg(windows)]
    {
        if is_wsl() { return wsl_pkg("up", on_line).map(|_| tf!("{engine} updated", engine = e.label())); }
        let id = match e { Engine::Podman => "Podman.CLI", Engine::Docker => "Docker.DockerCLI", Engine::Nerdctl => return Err(t("nerdctl has no winget package").into()) };
        let mut c = base("winget".into());
        c.args(["upgrade", "--id", id, "--exact", "--silent", "--disable-interactivity", "--accept-package-agreements", "--accept-source-agreements"]);
        let (code, out, _) = stream(c, &false.into(), on_line).map_err(|err| tf!("winget not found ({err}); update {engine} the way you installed it", err = err, engine = e.label()))?;
        if code == Some(0) { Ok(tf!("{engine} updated with winget", engine = e.label())) } else { Err(format!("{}\n{}", tf!("winget could not update {engine}:", engine = e.label()), last_lines(&out))) }
    }
    #[cfg(target_os = "macos")]
    {
        let mut c = base("brew".into());
        c.args(["upgrade", e.cli()]);
        let (code, out, err) = stream(c, &false.into(), on_line).map_err(|err| tf!("Homebrew not found ({err}); update {engine} the way you installed it", err = err, engine = e.label()))?;
        if code == Some(0) { Ok(tf!("{engine} updated with Homebrew", engine = e.label())) } else { Err(last_lines(&format!("{out}\n{err}"))) }
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    { let _ = on_line; Err(tf!("Update {engine} with your package manager", engine = e.label())) }
}

/// One row of `podman stats`; the CLI prints every number as text with units.
#[derive(Clone, Default, Debug)]
pub struct Stat {
    pub id: String,
    /// 100 is one core kept busy, so it can go up to 100 times `cores`.
    pub cpu: f64,
    /// See `cores`: the CLI does not print it with the rest.
    pub cores: u64,
    pub mem: u64,
    pub mem_limit: u64,
    pub mem_pct: f64,
    pub net: (u64, u64),
    pub block: (u64, u64),
    pub pids: u64,
}

/// "53.82MB" / "6.541kB" / "1.5GiB" -> bytes. Unknown text -> 0.
pub fn parse_bytes(t: &str) -> u64 {
    let t = t.trim();
    let at = t.find(|c: char| c.is_ascii_alphabetic()).unwrap_or(t.len());
    let n: f64 = t[..at].trim().parse().unwrap_or(0.0);
    let mul = match t[at..].to_ascii_lowercase().as_str() {
        "kb" => 1e3, "mb" => 1e6, "gb" => 1e9, "tb" => 1e12,
        "kib" => 1024.0, "mib" => 1048576.0, "gib" => 1073741824.0, "tib" => 1099511627776.0,
        _ => 1.0,
    };
    (n * mul) as u64
}

/// "1.624GB (65%)" in the units every other size is shown in: "1.5 GB (65%)".
pub fn size_text(t: &str) -> String {
    if !t.starts_with(|c: char| c.is_ascii_digit()) { return t.into(); }
    let (size, rest) = t.split_once(' ').unwrap_or((t, ""));
    format!("{} {rest}", human_size(parse_bytes(size))).trim_end().into()
}

fn parse_pair(t: &str) -> (u64, u64) {
    let mut p = t.split('/');
    (parse_bytes(p.next().unwrap_or("")), parse_bytes(p.next().unwrap_or("")))
}

fn pct(t: &str) -> f64 { t.trim().trim_end_matches('%').parse().unwrap_or(0.0) }

pub fn parse_stats(v: &Value) -> Vec<Stat> {
    v.as_array().map(|a| a.iter().map(|r| {
        let (mem, mem_limit) = parse_pair(s(r, "mem_usage"));
        Stat {
            id: s(r, "id").to_string(),
            cpu: pct(s(r, "cpu_percent")),
            cores: 0,
            mem, mem_limit,
            mem_pct: pct(s(r, "mem_percent")),
            net: parse_pair(s(r, "net_io")),
            block: parse_pair(s(r, "block_io")),
            pids: s(r, "pids").trim().parse().unwrap_or(0),
        }
    }).collect()).unwrap_or_default()
}

/// 1990. Anything older is a zero date (year 1, 1970) or a build tool's fixed one (1980), not when something happened.
const OLDEST: i64 = 631_152_000;

/// Time since a unix timestamp without the word "ago" ("3 h", "2 d"). Empty for a date that says nothing, see OLDEST.
pub fn since(unix: i64) -> String {
    if unix < OLDEST { return String::new(); }
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let d = (now - unix).max(0);
    match d {
        0..=59 => format!("{d} s"),
        60..=3599 => format!("{} min", d / 60),
        3600..=86399 => format!("{} h {} min", d / 3600, d % 3600 / 60),
        _ => format!("{} d {} h", d / 86400, d % 86400 / 3600),
    }
}

pub fn human_size(b: u64) -> String {
    let mut x = b as f64;
    for u in ["B", "KB", "MB", "GB", "TB"] {
        if x < 1024.0 {
            return if u == "B" { format!("{b} B") } else { format!("{x:.1} {u}") };
        }
        x /= 1024.0;
    }
    format!("{x:.1} PB")
}

/// "2 d ago", or empty for a date that says nothing, see OLDEST.
pub fn ago(unix: i64) -> String {
    if unix < OLDEST { return String::new(); }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let d = (now - unix).max(0);
    match d {
        0..=59 => t("just now").into(),
        60..=3599 => tf!("{n} min ago", n = d / 60),
        3600..=86399 => tf!("{n} h ago", n = d / 3600),
        _ => tf!("{n} d ago", n = d / 86400),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_and_ports() {
        assert_eq!(human_size(512), "512 B");
        assert_eq!(human_size(349_843_292), "333.6 MB");
        let v: Value = serde_json::from_str(
            r#"{"Names":["db"],"Ports":[{"host_port":5432,"container_port":5432}]}"#,
        )
        .unwrap();
        assert_eq!(first_name(&v), "db");
        assert_eq!(ports(&v), "5432:5432");
        assert_eq!(first_name(&serde_json::json!({"Names":null})), "<none>");
    }

    #[test]
    fn a_hung_command_is_killed_at_the_deadline() {
        let mut c = if cfg!(windows) { let mut c = Command::new("ping"); c.args(["-n", "6", "127.0.0.1"]); c } else { let mut c = Command::new("sleep"); c.arg("5"); c };
        let t = std::time::Instant::now();
        assert!(output_within(&mut c, 1).unwrap().is_none());
        assert!(t.elapsed().as_secs() < 3);
        let mut c = if cfg!(windows) { let mut c = Command::new("cmd"); c.args(["/c", "echo", "hi"]); c } else { let mut c = Command::new("echo"); c.arg("hi"); c };
        assert_eq!(String::from_utf8_lossy(&output_within(&mut c, 10).unwrap().unwrap().stdout).trim(), "hi");
    }

    #[test]
    fn a_process_left_holding_the_pipe_does_not_block() {
        let mut c = if cfg!(windows) { let mut c = Command::new("cmd"); c.args(["/c", "echo hi& start /b ping -n 8 127.0.0.1"]); c } else { let mut c = Command::new("sh"); c.args(["-c", "echo hi; sleep 7 &"]); c };
        let t = std::time::Instant::now();
        let out = output_within(&mut c, 6).unwrap().expect("the command itself ended");
        assert!(t.elapsed().as_secs() < 5 && String::from_utf8_lossy(&out.stdout).starts_with("hi"), "{:?} {out:?}", t.elapsed());
    }

    #[test]
    fn the_reason_of_a_failure_comes_first() {
        let run = "Unable to find image 'error-page:1' locally\ndocker: Error response from daemon: pull access denied\n\nRun 'docker run --help' for more information";
        assert_eq!(reason_first(run), "docker: Error response from daemon: pull access denied\nUnable to find image 'error-page:1' locally\n\nRun 'docker run --help' for more information");
        let nerdctl = "time=\"x\" level=warning msg=\"error reading config\"\ntime=\"x\" level=fatal msg=\"no such image\"";
        assert!(reason_first(nerdctl).starts_with("time=\"x\" level=fatal"));
        for same in ["Error response from daemon: No such container: a\nError response from daemon: No such container: b", "Cannot connect to the Docker daemon", "There is no distribution with the supplied name.\r\nError code: Wsl/Service/WSL_E_DISTRO_NOT_FOUND\r\nIf this error was unexpected, please file an issue", ""] { assert_eq!(reason_first(same), same); }
    }

    #[test]
    fn log_lines_are_cleaned_and_stamped() {
        // Recorded from Docker 29 (docker logs -t): colours, a progress bar, a window title, a link, a tab, an empty line.
        let raw = "2026-12-22T09:41:27.030464604Z \x1b[32mINFO\x1b[0m green\n2026-12-22T09:41:27.030480576Z 10%\r50%\r100% done\r\n2026-12-22T09:41:27.030482084Z \x1b]0;title\x07after\n\
                   2026-12-22T09:41:27.030483009Z \x1b]8;;http://x\x1b\\link\x1b]8;;\x1b\\ end\n2026-12-22T09:41:27.030483898Z a\tb\n2026-12-22T09:41:27.030484609Z \n2026-12-22T09:41:27.03Z bar 1\r\x1b[2Kbar 2\r\x1b[K";
        assert_eq!(log_view(raw, false), "INFO green\n100% done\nafter\nlink end\na\tb\n\nbar 2");
        assert!(log_view(raw, true).starts_with("2026-12-22 09:41:27 INFO green\n2026-12-22 09:41:27 100% done\n"));
        assert_eq!(log_view("2026-12-19T20:42:59.541959000+02:00 hello", true), "2026-12-19 20:42:59 hello");
        // No stamp of the engine's: the whole line stays.
        for l in ["plain text", "2026-12-19 no T", "2026-12-19T20:42:59 no zone", "é 2026", ""] { assert_eq!((log_view(l, true), log_view(l, false)), (l.into(), l.into())); }
        // Broken and rare sequences take nothing else with them.
        assert_eq!(clean("a\x1b[31\x1b[1mb\x1b(Bc\x1b7d\x1b"), "abcd");
        assert_eq!(clean("x\x1b\x1b[0my\x07\u{9b}\u{0}z"), "xyz");
    }

    #[test]
    fn a_prune_says_what_it_freed() {
        assert_eq!(reclaimed("Deleted Images:\ndeleted: sha256:1\n\nTotal reclaimed space: 1.624GB\n"), Some("1.5 GB".into()));
        assert_eq!(reclaimed("ID\tRECLAIMABLE\nabc\ttrue\nTotal:\t12.5kB"), Some("12.2 KB".into())); // builder prune
        for none in ["Total reclaimed space: 0B", "demo-tender-vol", ""] { assert_eq!(reclaimed(none), None, "{none}"); }
        assert_eq!((size_text("1.624GB (65%)"), size_text("0B"), size_text("N/A")), ("1.5 GB (65%)".into(), "0 B".into(), "N/A".into()));
    }

    #[test]
    fn dates_that_say_nothing_are_left_out() {
        let docker_zero = crate::docker::parse_time("0001-01-01 00:00:00 +0000 UTC");
        for d in [docker_zero, 0, 315_532_801] { assert_eq!((ago(d), since(d)), (String::new(), String::new()), "{d}"); }
        assert!(ago(OLDEST).ends_with(" d ago") && since(OLDEST).contains(" d "));
    }

    #[test]
    fn the_host_of_a_connection() {
        for (uri, host) in [("ssh://me@10.0.0.5:22/run/podman/podman.sock", "10.0.0.5"), ("ssh://build-box", "build-box"), ("tcp://[fd00::5]:2375", "fd00::5"), ("tcp://box.lan:2376", "box.lan"),
            ("unix:///var/run/docker.sock", ""), ("npipe:////./pipe/docker_engine", ""), ("ssh://core@127.0.0.1:53942/run/x.sock", ""), ("tcp://localhost:2375", ""), ("", "")] { assert_eq!(remote_host(uri), host, "{uri}"); }
        assert_eq!(["", "0.0.0.0", "::", "[::]", "127.0.0.1", "192.168.1.5", "fd00::5"].map(|ip| port_host(ip, "")), ["localhost", "localhost", "localhost", "localhost", "localhost", "192.168.1.5", "[fd00::5]"]);
        assert_eq!(["", "192.168.1.5"].map(|ip| port_host(ip, "box.lan")), ["box.lan", "192.168.1.5"]);
        assert_eq!(port_host("0.0.0.0", "fd00::5"), "[fd00::5]");
    }

    #[test]
    fn wsl_output_is_decoded() {
        let utf16: Vec<u8> = "Ошибка: нет\r\n".encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert_eq!(wsl_text(&utf16), "Ошибка: нет");
        assert_eq!(wsl_text("Ubuntu-24.04\n".as_bytes()), "Ubuntu-24.04");
        assert_eq!(wsl_text("é\n".as_bytes()), "é"); // UTF-8 with no zero byte stays UTF-8
    }

    #[test]
    fn machine_init_command() {
        let m = |name: &str| NewMachine { name: name.into(), cpus: 2, mem_mb: 2048, disk_gb: 50, rootful: true, start: false };
        assert_eq!(machine_init_args(&m(" dev ")).unwrap().join(" "), "machine init --cpus 2 --memory 2048 --disk-size 50 --rootful dev");
        assert!(machine_init_args(&m("")).is_err());
        assert!(machine_init_args(&m("a b")).is_err());
        assert!(machine_init_args(&m("--now")).is_err());
        assert!(machine_init_args(&NewMachine { mem_mb: 100, ..m("x") }).is_err());
        assert!(machine_init_args(&NewMachine { start: true, rootful: false, ..m("x") }).unwrap().ends_with(&["--now".into(), "x".into()]));
    }

    #[test]
    fn mac_terminal_command_is_quoted() {
        assert_eq!(sh_quote("it's"), "'it'\\''s'");
        let l = shell_line("/opt/homebrew/bin/podman", &[], "abc123");
        assert!(l.starts_with("'/opt/homebrew/bin/podman' exec -it 'abc123' sh -c 'command -v bash"));
        // A hostile name must stay one quoted word, and AppleScript quotes/backslashes must be escaped.
        let evil = shell_line("p", &[], "x'; rm -rf ~; '");
        assert!(evil.contains("'x'\\''; rm -rf ~; '\\'''"));
        assert_eq!(terminal_script("echo \"a\\b\""), "tell application \"Terminal\"\nactivate\ndo script \"echo \\\"a\\\\b\\\"\"\nend tell");
        assert!(MAC_DIRS.contains(&"/opt/homebrew/bin"));
        assert!(shell_line("docker", &conn_args(Engine::Docker, "work"), "abc").starts_with("'docker' '--context' 'work' exec -it 'abc'"));
    }

    #[test]
    fn the_connection_flag_follows_the_engine() {
        assert!(conn_args(Engine::Docker, "").is_empty() && conn_args(Engine::Podman, "").is_empty());
        assert_eq!(conn_args(Engine::Docker, "work"), ["--context", "work"]);
        assert_eq!(conn_args(Engine::Podman, "remote"), ["--connection", "remote"]);
        assert!(conn_args(Engine::Nerdctl, "work").is_empty(), "nerdctl has no connections");
    }

    #[test]
    fn connections_are_read_from_docker_lines_and_podman_arrays() {
        let d = parse_connections("{\"Current\":false,\"Name\":\"work\"}\n{\"Current\":true,\"Name\":\"default\"}\n");
        assert_eq!(d.iter().map(|c| (c.name.as_str(), c.default)).collect::<Vec<_>>(), [("work", false), ("default", true)]);
        let p = parse_connections(r#"[{"Name":"m1","URI":"ssh://x","Default":false},{"Name":"m1-root","Default":true}]"#);
        assert_eq!(p.iter().map(|c| (c.name.as_str(), c.default)).collect::<Vec<_>>(), [("m1", false), ("m1-root", true)]);
        assert!(parse_connections("").is_empty() && parse_connections("[]").is_empty());
    }

    #[test]
    fn volume_usage_from_json_and_from_the_text_report() {
        // Docker and nerdctl: sizes as text, links as text.
        let d = usage_json(r#"{"Images":[],"Volumes":[{"Name":"a","Links":"2","Size":"3MB"},{"Name":"b","Links":"0","Size":"0B"},{"Name":"c","Links":"N/A","Size":"N/A"}]}"#);
        assert_eq!((d["a"], d["b"], d.len()), ((3_000_000, 2), (0, 0), 2), "a size of N/A is left out");
        // Newer Podman: bytes and counts as numbers.
        assert_eq!(usage_json(r#"{"Volumes":[{"VolumeName":"v","Links":1,"Size":2048,"ReclaimableSize":0}]}"#)["v"], (2048, 1));
        assert!(usage_json("").is_empty() && usage_json("{}").is_empty() && usage_json("not json").is_empty());

        let t = "Images space usage:\n\nREPOSITORY  TAG\n\nLocal Volumes space usage:\n\nVOLUME NAME  LINKS  SIZE\ndemo-vol     1      1.05MB\nempty        0      0B\n\n";
        let u = usage_text(t);
        assert_eq!((u["demo-vol"], u["empty"], u.len()), ((1_050_000, 1), (0, 0), 2));
        assert!(usage_text("Images space usage:\n\nREPOSITORY  TAG\n").is_empty(), "no volume section");
        assert!(usage_text("Local Volumes space usage:\n\nVOLUME NAME  LINKS  SIZE\n").is_empty(), "no rows");
        assert_eq!(usage_text("Local Volumes space usage:\nVOLUME NAME  LINKS  SIZE\nx  3  2kB").len(), 1, "no trailing blank line");
    }

    #[test]
    fn usage_is_merged_into_volume_rows_and_read_back() {
        let mut rows = serde_json::json!([{ "Name": "a" }, { "Name": "gone" }]);
        let usage: Usage = [("a".to_string(), (5, 2))].into();
        add_usage(&mut rows, &usage);
        assert_eq!((rows[0]["UsedSize"].as_u64(), rows[0]["UsedBy"].as_u64()), (Some(5), Some(2)));
        assert!(rows[1].get("UsedSize").is_none(), "unknown volume: no size shown");
        assert_eq!(usage_of(&rows), usage);
    }

    /// Live check against a real engine: `TENDER_ENGINE=docker [TENDER_PATH=...] cargo test live_engine -- --ignored --nocapture`.
    /// Reads every list Tender shows, then runs, stops, starts and removes one throwaway `demo-tender-smoke` container.
    #[test]
    #[ignore]
    fn live_engine() {
        set_binary(&std::env::var("TENDER_PATH").unwrap_or_default());
        let e = std::env::var("TENDER_ENGINE").ok().and_then(|n| Engine::from_name(&n)).unwrap_or_else(detect);
        set_engine(e);
        println!("engine {e:?}: {}", run(&["--version"]).unwrap());
        let n = |args: &[&str]| { let v = json(args).unwrap_or_else(|err| panic!("{args:?}: {err}")); v.as_array().map_or(1, Vec::len) };
        println!("containers {} images {} volumes {} networks {}", n(&["ps", "-a", "--format", "json"]), n(&["images", "--format", "json"]), n(&["volume", "ls", "--format", "json"]), n(&["network", "ls", "--format", "json"]));
        let info = json(&["info", "--format", "json"]).unwrap();
        println!("info cpus {} mem {} | df rows {}", info["host"]["cpus"], info["host"]["memTotal"], n(&["system", "df", "--format", "json"]));
        let _ = run(&["rm", "-f", "demo-tender-smoke"]);
        run(&["pull", "docker.io/library/alpine:latest"]).unwrap();
        run(&["run", "-d", "--name", "demo-tender-smoke", "-p", "18080:80", "-e", "A=1", "docker.io/library/alpine:latest", "sh", "-c", "echo hello; sleep 300"]).unwrap();
        let ps = json(&["ps", "-a", "--format", "json"]).unwrap();
        let c = ps.as_array().unwrap().iter().find(|c| first_name(c) == "demo-tender-smoke").expect("demo container listed").clone();
        let id = s(&c, "Id").to_string();
        assert_eq!(s(&c, "State"), "running");
        assert_eq!(ports(&c), "18080:80");
        assert!(c["Created"].as_i64().unwrap() > 1_700_000_000, "created time parsed");
        let st = parse_stats(&json(&["stats", "--no-stream", "--format", "json"]).unwrap());
        assert!(st.iter().any(|x| id.starts_with(&x.id)), "stats keyed by short id");
        std::thread::sleep(std::time::Duration::from_secs(1));
        assert!(logs(&id, 500).unwrap().contains("hello"), "logs");
        assert!(run(&["inspect", &id]).unwrap().contains("demo-tender-smoke"), "inspect");
        run(&["exec", &id, "sh", "-c", "true"]).expect("shell probe");
        for a in [["stop", id.as_str()], ["start", id.as_str()], ["restart", id.as_str()]] { run(&a).unwrap_or_else(|err| panic!("{a:?}: {err}")); }
        run(&["rm", "-f", &id]).unwrap();
        println!("run/stop/start/restart/rm, logs, inspect, exec, stats: ok");
    }

    #[test]
    fn package_updates() {
        let u = pkg_update("docker.io 29.1.3-0ubuntu3 29.1.4-0ubuntu1").unwrap();
        assert!(u.newer);
        assert_eq!((u.current.as_str(), u.latest.as_str()), ("29.1.3-0ubuntu3", "29.1.4-0ubuntu1"));
        assert!(!pkg_update("docker.io 29.1.3 29.1.3").unwrap().newer);
        assert!(!pkg_update("docker.io 29.1.3 (none)").unwrap().newer);
        assert!(pkg_update("garbage").is_none());
        assert_eq!(last_lines("a\n\nb\nc\nd\n"), "b\nc\nd");
        assert_eq!(wsl_opts(&["wsl", "-d", "Ubuntu", "--", "docker"]), ["-d", "Ubuntu"]);
    }

    #[test]
    fn engine_from_path() {
        assert_eq!(engine_of_path("docker.exe"), Some(Engine::Docker));
        assert_eq!(engine_of_path("/Applications/Docker.app/Contents/Resources/bin/docker"), Some(Engine::Docker));
        assert_eq!(engine_of_path("/usr/local/bin/nerdctl"), Some(Engine::Nerdctl));
        assert_eq!(engine_of_path("/opt/homebrew/bin/finch"), Some(Engine::Nerdctl));
        assert_eq!(engine_of_path("Podman.EXE"), Some(Engine::Podman));
        assert_eq!(engine_of_path("/usr/bin/runc"), None);
        assert_eq!(engine_of_path(""), None);
        if cfg!(windows) {
            assert_eq!(engine_of_path("wsl -d Ubuntu -u root nerdctl"), Some(Engine::Nerdctl));
            assert_eq!(engine_of_path(r"C:\Program Files\Docker\Docker\resources\bin\docker.exe"), Some(Engine::Docker));
        }
    }

    #[test]
    fn logs_interleave_by_time() {
        let o = "2026-12-19T10:00:01Z first\n2026-12-19T10:00:03Z third";
        let e = "2026-12-19T10:00:02Z second-err";
        assert_eq!(merge_logs(o, e), "2026-12-19T10:00:01Z first\n2026-12-19T10:00:02Z second-err\n2026-12-19T10:00:03Z third");
        assert_eq!(merge_logs("", ""), "");
        // A line without a stamp stays with the one before it, whatever it starts with.
        assert_eq!(merge_logs("warning first\n2026-12-19T10:00:01Z a\nTraceback: x\n2026-12-19T10:00:03Z c", e), "warning first\n2026-12-19T10:00:01Z a\nTraceback: x\n2026-12-19T10:00:02Z second-err\n2026-12-19T10:00:03Z c");
        // nerdctl trims trailing zeros: .97 is .970, before .975; a stamp with no fraction is .000.
        assert_eq!(merge_logs("2026-12-19T18:42:06.97Z a\n2026-12-19T18:42:07Z c", "2026-12-19T18:42:06.975Z b\n2026-12-19T18:42:06Z z"),
            "2026-12-19T18:42:06Z z\n2026-12-19T18:42:06.97Z a\n2026-12-19T18:42:06.975Z b\n2026-12-19T18:42:07Z c");
    }

    #[test]
    fn versions_compare() {
        assert_eq!(parse_version("podman version 6.2.1"), Some((6, 2, 1)));
        assert_eq!(parse_version("v6.10.0"), Some((6, 10, 0)));
        assert_eq!(parse_version("v7.0"), Some((7, 0, 0)));
        assert_eq!(parse_version("nothing"), None);
        assert!(parse_version("v6.10.0") > parse_version("6.9.9")); // numeric, not text, order
        assert_eq!(parse_version("docker-v29.10.2"), Some((29, 10, 2))); // moby/moby release tag
        assert_eq!(parse_version("Docker version 29.10.0, build 1a2b3c4"), Some((29, 10, 0)));
        open_url("https://example.com/x&calc"); // refused, must not spawn anything
    }

    #[test]
    fn only_github_and_local_ports_open() {
        let _t = super::fake_engine::TURN.lock().unwrap_or_else(|p| p.into_inner()); // the remote host is process-wide
        for u in ["https://github.com/a/b/releases/tag/v1", "http://localhost:18090", "http://localhost:5", "http://192.168.1.5:80", "http://[fd00::5]:80"] { assert!(url_ok(u), "{u}"); }
        for u in ["http://localhost:", "http://localhost:80/x", "http://localhost:80&calc", "http://localhost:123456", "http://localhost.evil.com:80", "http://build-box:80", "http://:80", "http://[::1&calc]:80", "http://[fe80::1%eth0]:80", "http://1.2.3.4&calc:80", "https://evil.com/", "file:///c:/x.exe", "https://github.com/a b"] { assert!(!url_ok(u), "{u}"); }
    }

    #[test]
    fn tcp_ports_link_to_their_first_host_port() {
        let _t = super::fake_engine::TURN.lock().unwrap_or_else(|p| p.into_inner());
        let c = serde_json::json!({ "Ports": [
            { "host_port": 18090, "container_port": 80, "range": 3, "protocol": "tcp" },
            { "host_port": 15353, "container_port": 53, "protocol": "udp" },
            { "host_ip": "127.0.0.1", "host_port": 5432, "container_port": 5432 }] });
        assert_eq!(port_items(&c), vec![("18090-18092:80-82".to_string(), Some("http://localhost:18090".to_string())), ("15353:53/udp".to_string(), None), ("5432:5432".to_string(), Some("http://localhost:5432".to_string()))]);
        assert_eq!(ports(&c), "18090-18092:80-82, 15353:53/udp, 5432:5432");
        let c = serde_json::json!({ "Ports": [{ "host_ip": "192.168.1.5", "host_port": 80, "container_port": 80 }, { "host_ip": "fe80::1%eth0", "host_port": 81, "container_port": 81 }] });
        assert_eq!(port_items(&c), vec![("80:80".to_string(), Some("http://192.168.1.5:80".to_string())), ("81:81".to_string(), None)], "no link that would not open");
    }

    #[test]
    fn stats_text_is_parsed() {
        assert_eq!(parse_bytes("53.82MB"), 53_820_000);
        assert_eq!(parse_bytes("6.541kB"), 6_541);
        assert_eq!(parse_bytes("1GiB"), 1_073_741_824);
        assert_eq!(parse_bytes("0B"), 0);
        assert_eq!(parse_bytes("garbage"), 0);
        let v: Value = serde_json::from_str(
            r#"[{"id":"0655f6053a5a","cpu_percent":"0.03%","mem_usage":"53.82MB / 16.61GB","mem_percent":"0.32%","net_io":"47.24kB / 6.541kB","block_io":"101.8MB / 1.253MB","pids":"6"}]"#,
        ).unwrap();
        let st = parse_stats(&v);
        assert_eq!(st.len(), 1);
        assert_eq!((st[0].cpu, st[0].mem, st[0].mem_limit, st[0].pids), (0.03, 53_820_000, 16_610_000_000, 6));
        assert_eq!(st[0].net, (47_240, 6_541));
        assert_eq!(st[0].block, (101_800_000, 1_253_000));
    }
}

/// The real backend driven against `examples/fake_engine.rs` (built by `cargo test`) answering from `tests/fixtures/<engine>.txt`.
/// No engine needs to be installed or running; the CLI path is only set in memory, never in the user's settings.
#[cfg(test)]
pub(crate) mod fake_engine {
    use super::*;

    /// set_binary and set_engine are process-wide, so these tests take turns.
    pub(crate) static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());

    /// Points the backend at a copy of the fake named after `e`; returns the copy's call log.
    fn use_fake(e: Engine) -> std::path::PathBuf {
        // target/<profile>/examples/, found by walking up from the test binary (its own folder differs between Cargo versions).
        let exe = format!("fake_engine{}", std::env::consts::EXE_SUFFIX);
        let fake = std::env::current_exe().unwrap().ancestors().map(|d| d.join("examples").join(&exe)).find(|p| p.is_file())
            .expect("examples/fake_engine not built: run plain `cargo test`, which builds examples");
        let dir = std::env::temp_dir().join(format!("tender-fake-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let copy = dir.join(format!("{}{}", e.cli(), std::env::consts::EXE_SUFFIX));
        std::fs::copy(&fake, &copy).unwrap();
        let log = dir.join("calls.log");
        let _ = std::fs::remove_file(&log);
        set_binary(copy.to_str().unwrap());
        set_connection("", "");
        set_engine(detect());
        assert_eq!(engine(), e, "engine detected from the CLI's file name");
        log
    }

    fn rows(args: &[&str]) -> Vec<Value> {
        json(args).unwrap_or_else(|e| panic!("{args:?}: {e}")).as_array().cloned().unwrap_or_else(|| panic!("{args:?}: not a list"))
    }

    #[test]
    fn docker_lists_reach_the_views_in_podman_shapes() {
        let _t = TURN.lock().unwrap_or_else(|p| p.into_inner());
        let log = use_fake(Engine::Docker);
        assert!(query(&["--version"]).unwrap().starts_with("Docker version 29"));
        let c = rows(&["ps", "-a", "--format", "json"]);
        assert_eq!((first_name(&c[0]), s(&c[0], "State")), ("demo-tender-done".into(), "exited"));
        assert_eq!(c[0]["ExitCode"], 0, "parsed from \"Exited (0) ...\"");
        let web = &c[1];
        assert_eq!((s(web, "State"), web["Labels"]["com.docker.compose.project"].as_str()), ("running", Some("demo-tender")));
        // Docker 29 lists each port of a published range on its own, with IPv4 and IPv6 rows.
        assert_eq!(ports(web), "15353:53/udp, 18090:80, 18091:81, 18092:82");
        let i = rows(&["images", "--format", "json"]);
        assert_eq!(i.len(), 3, "two tags of one image merge, and the untagged image Docker 29 lists only on request is there");
        assert_eq!(i[0]["Names"], serde_json::json!(["demo-tender/alpine:extra", "alpine:3.21"]));
        assert_eq!(i[1]["Names"], serde_json::json!(["postgres@sha256:2762d2f8b44d58d8c7a90355ee21650a00713ea10f5e5e415a63af70e90fb703"]), "pulled by digest");
        assert_eq!((i[2]["Names"].clone(), i[2]["Size"].as_u64()), (serde_json::json!([]), Some(736_000_000)));
        assert_eq!(s(&rows(&["volume", "ls", "--format", "json"])[0], "Name"), "demo-tender-vol");
        let c = connections().unwrap();
        assert_eq!((c[0].name.as_str(), c[0].default), ("default", true));
        let n = rows(&["network", "ls", "--format", "json"]);
        assert_eq!((n[0]["subnets"][0]["subnet"].as_str(), n[1]["subnets"][0]["subnet"].as_str()), (Some("172.17.0.0/16"), Some("172.18.0.0/16")), "though inspect failed over the third, removed meanwhile");
        assert_eq!((s(&n[2], "name"), n[2].get("subnets")), ("demo-tender-gone", None));
        assert!(rows(&["pod", "ps", "--format", "json"]).is_empty());
        let st = parse_stats(&json(&["stats", "--no-stream", "--format", "json"]).unwrap());
        assert!(s(web, "Id").starts_with(&st[0].id));
        assert_eq!(json(&["info", "--format", "json"]).unwrap()["host"]["cpus"], 24);
        let df = rows(&["system", "df", "--format", "json"]);
        assert_eq!((df[0]["RawSize"].as_u64(), s(&df[0], "Reclaimable")), (Some(1_738_000_000), "1.6 GB (99%)"), "in the units of the size next to it");
        assert_eq!(reclaimed(&run(&["volume", "prune", "-a", "-f"]).unwrap()), Some("1.5 GB".into()));
        assert!(run(&["run", "-d", "demo-tender/nope:1"]).unwrap_err().starts_with("docker: Error response from daemon: pull access denied"));
        // One `system df -v` puts each volume's size and users into the list rows the Volumes tab draws.
        let v = volumes_with_usage(json(&["volume", "ls", "--format", "json"]).unwrap(), None);
        assert_eq!((v[0]["UsedSize"].as_u64(), v[0]["UsedBy"].as_u64()), (Some(3_000_000), Some(0)));
        assert_eq!(volumes_with_usage(v.clone(), Some(&v)), v, "a timed poll reuses the sizes it has");
        assert!(logs(s(web, "Id"), 500).unwrap().ends_with("Z hello\n2026-12-19T18:40:07.081496064Z oops"));
        // What the Remove buttons send: -v takes anonymous volumes along (checked live: named volumes stay).
        let rm = |ids: &[&str]| { let a = crate::views::rm_args(&ids.iter().map(|i| i.to_string()).collect::<Vec<_>>()); run(&a.iter().map(String::as_str).collect::<Vec<_>>()) };
        let (a, b) = ("e2a08522a7c16d5d3237b9e56ff1721ea60e8438336842aa4a25bfe60a76f59c", "f53c2f42cce1470e7f0044222e5a551ce91a9788672b5764729df9819d5a79b0");
        assert_eq!(rm(&[a, b]).unwrap(), format!("{a}\n{b}"));
        assert_eq!(rm(&["missing"]).unwrap_err(), "Error response from daemon: No such container: missing");
        // With a context chosen, `--context <name>` is the first argument of every command, logs included.
        set_connection("docker", "work");
        let _ = (run(&["ps"]), query(&["info"]), logs("x", 500), connections());
        assert!(json(&["system", "df", "--format", "json"]).is_err(), "Docker's df error is reported");
        assert!(json(&["info", "--format", "json"]).unwrap_err().starts_with("permission denied"), "not a page of zeros");
        // Auto probes the context the user picked, not Docker's default, and leaves other engines alone.
        assert_eq!((ps_probe(Engine::Docker).join(" "), ps_probe(Engine::Podman).join(" ")), ("--context work ps".into(), "ps".into()));
        // The container list learns where the context leads; ports bound to every address are then at that host.
        let port = |ip: &str| port_items(&serde_json::json!({ "Ports": [{ "host_ip": ip, "host_port": 80, "container_port": 80 }] })).remove(0).1.unwrap();
        assert_eq!(port("0.0.0.0"), "http://localhost:80");
        let _ = (json(&["ps", "-a", "--format", "json"]), json(&["ps", "-a", "--format", "json"]));
        assert_eq!((port("0.0.0.0"), port("10.0.0.9")), ("http://build-box.lan:80".into(), "http://10.0.0.9:80".into()));
        assert!(url_ok("http://build-box.lan:80") && !url_ok("http://build-box:80"));
        // A name picked under Podman (Auto now finding Docker) is not passed: it would aim every command at nothing.
        set_connection("podman", "elsewhere");
        let _ = run(&["version"]);
        set_connection("", "");
        let _ = json(&["ps", "-a", "--format", "json"]);
        assert_eq!(port("0.0.0.0"), "http://localhost:80", "back on the default context");
        let calls = std::fs::read_to_string(log).unwrap();
        assert_eq!(calls.matches("context ls").count(), 5, "two by the test itself, and only one per change of connection: {calls}");
        assert!(calls.contains("--context work ps\n") && calls.contains("--context work info\n") && calls.contains("--context work logs --tail 500 -t x\n"), "{calls}");
        assert!(calls.contains("\ncontext ls --format {{json .}}\n") && !calls.contains("--context work context"), "the list is read without the flag: {calls}");
        assert!(calls.contains("\nversion\n") && !calls.contains("elsewhere"), "another engine's connection is ignored: {calls}");
        assert_eq!(calls.matches("system df -v --format {{json .}}\n").count(), 1, "the reuse made no second df: {calls}");
        assert!(calls.contains(&format!("rm -f -v {a} {b}\n")) && calls.contains("rm -f -v missing\n"), "{calls}");
    }

    #[test]
    fn nerdctl_lists_without_a_state_column() {
        let _t = TURN.lock().unwrap_or_else(|p| p.into_inner());
        use_fake(Engine::Nerdctl);
        let c = rows(&["ps", "-a", "--format", "json"]);
        assert_eq!((s(&c[0], "State"), s(&c[1], "State")), ("exited", "running"), "state read from Status (a bare \"Up\")");
        assert_eq!(c[0]["ExitCode"], 0);
        assert_eq!(ports(&c[1]), "15453:53/udp, 18190-18192:80-82", "nerdctl prints ranges collapsed");
        assert_eq!(rows(&["images", "--format", "json"]).len(), 1);
        let n = rows(&["network", "ls", "--format", "json"]);
        assert_eq!((n[0]["subnets"][0]["subnet"].as_str(), n[1]["subnets"][0]["subnet"].as_str()), (Some("10.4.1.0/24"), Some("10.4.0.0/24")));
        assert_eq!(rows(&["system", "df", "--format", "json"]).len(), 4, "nerdctl 2.4 has system df; BuildKit warnings go to stderr");
        assert_eq!(parse_stats(&json(&["stats", "--no-stream", "--format", "json"]).unwrap())[0].id, "6f2715e9e867");
        assert!(n.iter().all(|n| s(n, "driver").is_empty()), "nerdctl has no driver column: left empty, not made up");
        // An old nerdctl does not know -a, and takes named volumes without it.
        assert_eq!(run(&["volume", "prune", "-a", "-f"]).unwrap(), "Deleted Volumes:\ndemo-tender-vol");
        // nerdctl exits 0 with empty stdout for `rm -f` of a missing container: that is reported, not shown as done.
        assert_eq!(run(&["rm", "-f", "-v", "missing"]).unwrap_err(), "Nothing was removed: the container is already gone");
        set_connection("docker", "work");
        assert_eq!((query(&["--version"]).is_ok(), connection()), (true, String::new()), "nerdctl ignores the setting: the call with no flag has a fixture");
        set_connection("", "");
    }

    #[test]
    fn stopping_the_last_of_a_pod_stops_its_infra_container() {
        let c = |id: &str, state: &str, infra: &str| serde_json::json!({ "Id": id, "State": state, "InfraId": infra });
        let list = Value::Array(vec![c("a", "running", "I"), c("b", "running", "I"), c("d", "exited", "I"), c("e", "running", "J"), c("f", "paused", "J"), c("g", "running", "")]);
        let stop = |ids: &str| with_infra(Some(&list), ids.split(' ').map(String::from).collect()).join(" ");
        assert_eq!(stop("stop a b"), "stop a b I");
        assert_eq!(stop("stop a"), "stop a", "b still needs it");
        assert_eq!(stop("stop e"), "stop e", "so does a paused one");
        assert_eq!(stop("stop a b e g"), "stop a b e g I");
        assert_eq!(with_infra(None, vec!["stop".into(), "a".into()]), ["stop", "a"]);
    }

    #[test]
    fn podman_json_is_read_as_is() {
        let _t = TURN.lock().unwrap_or_else(|p| p.into_inner());
        let log = use_fake(Engine::Podman);
        assert_eq!((cores(), cores()), (24, 24));
        assert_eq!(std::fs::read_to_string(log).unwrap().matches("info").count(), 1, "asked once");
        let c = rows(&["ps", "-a", "--format", "json"]);
        assert_eq!(c.len(), 3, "the pod's infra container is left out: Podman refuses to remove it without its pod");
        let web = c.iter().find(|c| first_name(c) == "demo-tender-web").unwrap();
        assert_eq!(ports(web), "18290-18292:80-82, 15553:53/udp");
        assert_eq!(c.iter().filter(|c| s(c, "PodName") == "demo-tender-pod").count(), 1);
        let infra = s(c.iter().find(|c| s(c, "PodName") == "demo-tender-pod").unwrap(), "InfraId");
        assert!(infra.starts_with("f9a6e43b3664") && s(web, "InfraId").is_empty(), "only members of the pod know its infra container");
        assert!(c.iter().all(|c| c["ExitCode"].is_i64()), "podman reports ExitCode itself");
        assert_eq!(s(&rows(&["pod", "ps", "--format", "json"])[0], "Name"), "demo-tender-pod");
        assert_eq!(s(&rows(&["machine", "list", "--format", "json"])[0], "VMType"), "wsl");
        assert_eq!(parse_stats(&json(&["stats", "--no-stream", "--format", "json"]).unwrap()).len(), 3);
        assert_eq!(json(&["info", "--format", "json"]).unwrap()["host"]["cpus"], 24);
        let df = rows(&["system", "df", "--format", "json"]);
        assert_eq!((df.len(), s(&df[1], "Reclaimable")), (3, "24.1 KB (33%)"));
        // Podman 5 takes every unused volume and has no -a; Podman 6 needs it.
        assert_eq!(run(&["volume", "prune", "-a", "-f"]).unwrap(), "demo-tender-vol");
        assert!(port_items(web)[0].1.as_deref() == Some("http://localhost:18290"), "a machine's connection is ssh to 127.0.0.1");
        assert!(logs(s(web, "Id"), 500).unwrap().ends_with("hello\n2026-12-19T20:42:59.542783000+02:00 oops"));
        // 5.8 has no JSON for `df -v`: the first try fails (no fixture here) and the text report is read instead.
        let v = volumes_with_usage(json(&["volume", "ls", "--format", "json"]).unwrap(), None);
        assert_eq!((v[0]["UsedSize"].as_u64(), v[0]["UsedBy"].as_u64()), (Some(1_050_000), Some(1)));
        assert!(json(&["volume", "inspect", "x"]).unwrap_err().contains("no fixture"), "unknown calls fail loudly");
    }
    #[test]
    fn a_pull_streams_and_can_be_cancelled() {
        let _t = TURN.lock().unwrap_or_else(|p| p.into_inner());
        use_fake(Engine::Docker);
        let mut seen = vec![];
        assert!(pull("alpine:3.21", &false.into(), |l| seen.push(l)).unwrap().contains("Pull complete"));
        // Both pipes, cleaned, without the empty line; the newest of a burst is shown.
        assert_eq!(seen[seen.len() - 4..], ["f18232174bc9: Pulling fs layer", "WARNING: a line on stderr", "f18232174bc9: Pull complete", "Status: Downloaded newer image for alpine:3.21"]);
        assert_eq!(seen.iter().filter(|l| l.ends_with("fs layer")).count(), 1, "a repeated line is passed on once");
        assert!(pull("demo-tender/nope:1", &false.into(), |_| {}).unwrap_err().starts_with("Error response from daemon: pull access denied"));
        assert!(pull("--all-tags", &false.into(), |_| {}).unwrap_err().contains("cannot start with -"));
        let (stop, t) = (std::sync::atomic::AtomicBool::new(false), std::time::Instant::now());
        std::thread::scope(|sc| {
            sc.spawn(|| { std::thread::sleep(std::time::Duration::from_millis(600)); stop.store(true, std::sync::atomic::Ordering::Relaxed); });
            assert_eq!(pull("demo-tender/slow", &stop, |_| {}).unwrap_err(), "Cancelled", "while no output comes");
        });
        assert!(t.elapsed().as_secs() < 5, "{:?}", t.elapsed());
    }

    #[test]
    fn the_typed_cli_is_tested_without_being_used() {
        let _t = TURN.lock().unwrap_or_else(|p| p.into_inner());
        use_fake(Engine::Nerdctl);
        let used = bin();
        let dir = std::env::temp_dir().join(format!("tender fake {}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let copy = dir.join(format!("docker{}", std::env::consts::EXE_SUFFIX));
        std::fs::copy(std::path::Path::new(&used), &copy).unwrap();
        assert!(test_cli(&format!("  \"{}\" ", copy.display())).unwrap().starts_with("Docker version 29"), "quotes, spaces around and inside");
        assert!(test_cli("no-such-cli").unwrap_err().starts_with("Cannot run no-such-cli: "));
        assert_eq!((bin(), engine()), (used, Engine::Nerdctl));
        set_binary(&format!(" \"{}\"", copy.display()));
        assert!(query(&["--version"]).is_ok(), "what passes the test also works once saved");
        let _ = std::fs::remove_dir_all(dir);
    }
}
