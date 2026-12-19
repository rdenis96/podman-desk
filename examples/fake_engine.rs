//! Stand-in for the podman / docker / nerdctl CLIs, so tests can drive the real backend without installing an engine.
//! Tests copy this binary into a temp folder as `podman`, `docker` or `nerdctl`; the name picks the fixture file
//! `tests/fixtures/<name>.txt`. Every call is appended to `calls.log` next to the copy, so tests can check what was run.
//!
//! Fixture format: a line `> <args>` starts the canned stdout for exactly those arguments (joined by one space).
//! `!> <args>` does the same for an error: the text goes to stderr and the exit code is 1.
//! Arguments with no fixture fail with exit 125, so a typo in a test shows up instead of reading as an empty list.
use std::io::Write;

fn main() {
    let exe = std::env::current_exe().expect("own path");
    let name = exe.file_stem().and_then(|s| s.to_str()).unwrap_or_default().to_string();
    let args = std::env::args().skip(1).collect::<Vec<_>>().join(" ");
    if let Ok(mut log) = std::fs::OpenOptions::new().create(true).append(true).open(exe.with_file_name("calls.log")) {
        let _ = writeln!(log, "{args}");
    }
    let path = format!("{}/tests/fixtures/{name}.txt", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| { eprintln!("fake {name}: {path}: {e}"); std::process::exit(125) });
    let (mut found, mut failed, mut body) = (false, false, String::new());
    for line in text.lines() {
        let head = line.strip_prefix("> ").map(|a| (a, false)).or_else(|| line.strip_prefix("!> ").map(|a| (a, true)));
        match head {
            Some(_) if found => break,
            Some((a, err)) if a == args => (found, failed) = (true, err),
            _ if found => { body.push_str(line); body.push('\n'); }
            _ => {}
        }
    }
    if !found { eprintln!("fake {name}: no fixture for `{args}`"); std::process::exit(125) }
    if failed { eprint!("{body}"); std::process::exit(1) }
    print!("{body}");
}
