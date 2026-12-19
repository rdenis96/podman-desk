//! Thin wrapper over the `podman` CLI. Everything returns plain `serde_json::Value`
//! so the UI reads only the fields it shows.
use serde_json::Value;
use std::process::Command;

static BIN: std::sync::RwLock<String> = std::sync::RwLock::new(String::new());

/// Custom podman executable from Settings; empty means `podman` from PATH.
pub fn set_binary(path: &str) {
    *BIN.write().unwrap() = path.to_string();
}

fn bin() -> String {
    let b = BIN.read().unwrap();
    if b.is_empty() { "podman".into() } else { b.clone() }
}

fn cmd() -> Command {
    let mut c = Command::new(bin());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    c
}

pub fn run(args: &[&str]) -> Result<String, String> {
    let out = cmd().args(args).output().map_err(|e| format!("podman not found ({e}). Install the Podman CLI (winget install Podman.CLI) or set its path in Settings"))?;
    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if out.status.success() {
        Ok(text)
    } else {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        Err(if err.is_empty() { text } else { err })
    }
}

pub fn json(args: &[&str]) -> Result<Value, String> {
    let s = run(args)?;
    if s.is_empty() {
        return Ok(Value::Array(vec![]));
    }
    serde_json::from_str(&s).map_err(|e| format!("bad JSON from podman: {e}"))
}

/// Interleaves the two streams by their `-t` timestamps (same offset on every line, so text order works).
pub fn merge_logs(out: &str, err: &str) -> String {
    let ts = |l: &&str| l.split(' ').next().unwrap_or("").to_string();
    let mut lines: Vec<&str> = out.lines().chain(err.lines()).collect();
    lines.sort_by_key(ts); // stable: equal stamps keep stdout before stderr
    lines.join("\n")
}

/// Container logs, last 500 lines, stdout and stderr in the order they were written.
pub fn logs(id: &str) -> Result<String, String> {
    let out = cmd().args(["logs", "--tail", "500", "-t", id]).output().map_err(|e| e.to_string())?;
    let t = merge_logs(&String::from_utf8_lossy(&out.stdout), &String::from_utf8_lossy(&out.stderr));
    if out.status.success() { Ok(t) } else { Err(t) }
}

/// Opens an interactive shell (bash if the image has it, else sh) in a new console window.
/// A quick probe first, so a container without a shell or not running gives a readable error instead of a window that flashes shut.
pub fn open_shell(id: &str) -> Result<(), String> {
    run(&["exec", id, "sh", "-c", "true"]).map_err(|e| format!("Cannot open a shell: {e}"))?;
    let mut c = Command::new(bin());
    c.args(["exec", "-it", id, "sh", "-c", "command -v bash >/dev/null 2>&1 && exec bash || exec sh"]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0000_0010); // CREATE_NEW_CONSOLE; no cmd.exe, so paths with spaces are fine
    }
    c.spawn().map(|_| ()).map_err(|e| format!("Cannot start podman: {e}"))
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

pub fn ports(v: &Value) -> String {
    v.get("Ports")
        .and_then(|p| p.as_array())
        .map(|a| {
            a.iter()
                .map(|p| {
                    let g = |k| p.get(k).and_then(Value::as_u64).unwrap_or(0);
                    format!("{}:{}", g("host_port"), g("container_port"))
                })
                .collect::<Vec<_>>()
                .join(", ")
        })
        .unwrap_or_default()
}

pub struct NewMachine { pub name: String, pub cpus: u32, pub mem_mb: u32, pub disk_gb: u32, pub rootful: bool, pub start: bool }

/// Arguments for `podman machine init`. The name goes straight to the CLI, so it is limited to safe characters.
pub fn machine_init_args(m: &NewMachine) -> Result<Vec<String>, String> {
    let name = m.name.trim();
    if name.is_empty() { return Err("Give the machine a name".into()); }
    if !name.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c)) || name.starts_with('-') {
        return Err("Use letters, digits, - _ . only (not starting with -)".into());
    }
    if m.cpus == 0 || m.mem_mb < 512 || m.disk_gb == 0 { return Err("Need at least 1 CPU, 512 MB memory and 1 GB disk".into()); }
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

/// Compares `podman --version` with the latest GitHub release (curl.exe ships with Windows 10+).
/// Only the release endpoint is contacted; nothing about the machine or containers is sent.
pub fn check_update() -> Result<Update, String> {
    let current = run(&["--version"])?;
    let mut c = Command::new("curl.exe");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000);
    }
    let out = c
        .args(["-sL", "-m", "10", "-H", "User-Agent: tender", "https://api.github.com/repos/containers/podman/releases/latest"])
        .output()
        .map_err(|e| format!("update check needs curl: {e}"))?;
    let v: Value = serde_json::from_slice(&out.stdout).map_err(|_| "could not reach GitHub to check for updates".to_string())?;
    let tag = v.get("tag_name").and_then(Value::as_str).ok_or("GitHub did not return a release (rate limited or offline)")?;
    let (cur, new) = (parse_version(&current).ok_or("unknown podman version")?, parse_version(tag).ok_or("unknown release tag")?);
    Ok(Update {
        current: format!("{}.{}.{}", cur.0, cur.1, cur.2),
        latest: format!("{}.{}.{}", new.0, new.1, new.2),
        url: s(&v, "html_url").to_string(),
        newer: new > cur,
    })
}

/// Opens an https GitHub link in the default browser. Anything else is refused: the URL goes through cmd.
pub fn open_url(url: &str) {
    let ok = url.starts_with("https://github.com/") && !url.contains(|c: char| c.is_whitespace() || "&|^<>\"%".contains(c));
    if ok {
        let _ = Command::new("cmd").args(["/c", "start", "", url]).spawn();
    }
}

/// Runs `winget upgrade` for the Podman CLI in a visible console so progress and errors are seen.
pub fn upgrade_cli() {
    let msg = "winget upgrade --id Podman.CLI --exact || echo Podman was not installed with winget. Update it the way you installed it: https://github.com/containers/podman/releases";
    let _ = Command::new("cmd").args(["/c", "start", "Update Podman", "cmd", "/k", msg]).spawn();
}

/// One row of `podman stats`; the CLI prints every number as text with units.
#[derive(Clone, Default, Debug)]
pub struct Stat {
    pub id: String,
    pub cpu: f64,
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
            mem, mem_limit,
            mem_pct: pct(s(r, "mem_percent")),
            net: parse_pair(s(r, "net_io")),
            block: parse_pair(s(r, "block_io")),
            pids: s(r, "pids").trim().parse().unwrap_or(0),
        }
    }).collect()).unwrap_or_default()
}

/// Time since a unix timestamp without the word "ago" ("3 h", "2 d").
pub fn since(unix: i64) -> String {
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

pub fn ago(unix: i64) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let d = (now - unix).max(0);
    match d {
        0..=59 => "just now".into(),
        60..=3599 => format!("{} min ago", d / 60),
        3600..=86399 => format!("{} h ago", d / 3600),
        _ => format!("{} d ago", d / 86400),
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
    fn logs_interleave_by_time() {
        let o = "2026-12-19T10:00:01Z first\n2026-12-19T10:00:03Z third";
        let e = "2026-12-19T10:00:02Z second-err";
        assert_eq!(merge_logs(o, e), "2026-12-19T10:00:01Z first\n2026-12-19T10:00:02Z second-err\n2026-12-19T10:00:03Z third");
        assert_eq!(merge_logs("", ""), "");
    }

    #[test]
    fn versions_compare() {
        assert_eq!(parse_version("podman version 6.2.1"), Some((6, 2, 1)));
        assert_eq!(parse_version("v6.10.0"), Some((6, 10, 0)));
        assert_eq!(parse_version("v7.0"), Some((7, 0, 0)));
        assert_eq!(parse_version("nothing"), None);
        assert!(parse_version("v6.10.0") > parse_version("6.9.9")); // numeric, not text, order
        open_url("https://example.com/x&calc"); // refused, must not spawn anything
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
