//! Launch at login: a value in the user's Run registry key (Windows) or a launch agent file (macOS). Only the Settings
//! toggle calls `set`; the builders below are pure so they can be tested without touching either.
use crate::i18n::t;
use std::path::PathBuf;

const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
const NAME: &str = "Tender";
const LABEL: &str = "com.tender.app";

/// `reg.exe` arguments that make `exe` start at sign-in. The path is quoted so a space in it stays one program.
pub fn add_args(exe: &str) -> Vec<String> {
    ["add", RUN_KEY, "/v", NAME, "/t", "REG_SZ", "/d"].map(String::from).into_iter().chain([format!("\"{exe}\""), "/f".into()]).collect()
}

pub fn delete_args() -> Vec<String> { ["delete", RUN_KEY, "/v", NAME, "/f"].map(String::from).into() }

pub fn query_args() -> Vec<String> { ["query", RUN_KEY, "/v", NAME].map(String::from).into() }

/// ~/Library/LaunchAgents/com.tender.app.plist
pub fn plist_path(home: &str) -> PathBuf { PathBuf::from(home).join("Library").join("LaunchAgents").join(format!("{LABEL}.plist")) }

/// The launch agent: run `exe` when the user logs in. No launchctl: macOS reads the folder at the next login.
pub fn plist(exe: &str) -> String {
    let exe = exe.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n<dict>\n  <key>Label</key>\n  <string>{LABEL}</string>\n  <key>ProgramArguments</key>\n  <array>\n    <string>{exe}</string>\n  </array>\n  <key>RunAtLoad</key>\n  <true/>\n</dict>\n</plist>\n")
}

fn reg(args: Vec<String>) -> Result<std::process::Output, String> {
    let mut c = std::process::Command::new("reg.exe");
    c.args(args);
    #[cfg(windows)]
    { use std::os::windows::process::CommandExt; c.creation_flags(0x0800_0000); } // CREATE_NO_WINDOW
    c.output().map_err(|e| e.to_string())
}

fn agent_file() -> Option<PathBuf> { std::env::var("HOME").ok().map(|h| plist_path(&h)) }

/// Whether Tender really starts at login right now: asks the registry / reads the file, never trusts the saved setting.
/// An entry left by a moved or older copy does not count: it would start something else, or nothing.
pub fn is_enabled() -> bool {
    let Ok(exe) = std::env::current_exe() else { return false };
    let exe = exe.to_string_lossy();
    if cfg!(windows) { reg(query_args()).is_ok_and(|o| o.status.success() && points_at(&String::from_utf8_lossy(&o.stdout), &exe)) }
    else if cfg!(target_os = "macos") { agent_file().and_then(|p| std::fs::read_to_string(p).ok()).is_some_and(|t| t.contains(&plist(&exe))) }
    else { false }
}

/// Whether `reg query` output holds exactly this exe, quoted as `add_args` writes it (Windows paths ignore case).
fn points_at(query: &str, exe: &str) -> bool { query.to_lowercase().contains(&format!("\"{exe}\"").to_lowercase()) }

/// Turns launch at login on or off; the error is the text to show.
pub fn set(on: bool) -> Result<(), String> {
    if !cfg!(any(windows, target_os = "macos")) { return Err(t("Launch at login is not available on this system").into()); }
    if cfg!(windows) {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let o = reg(if on { add_args(&exe.to_string_lossy()) } else { delete_args() })?;
        // Deleting a value that is not there is already the wanted state.
        if o.status.success() || !on && !is_enabled() { Ok(()) } else { Err(String::from_utf8_lossy(&o.stderr).trim().to_string()) }
    } else {
        let file = agent_file().ok_or_else(|| t("Cannot find the home folder").to_string())?;
        if on {
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            std::fs::create_dir_all(file.parent().unwrap_or(&file)).map_err(|e| e.to_string())?;
            std::fs::write(&file, plist(&exe.to_string_lossy())).map_err(|e| e.to_string())
        } else {
            match std::fs::remove_file(&file) { Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()), _ => Ok(()) }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_login_entry_counts_only_when_it_starts_this_exe() {
        let out = "\r\nHKEY_CURRENT_USER\\Software\\Microsoft\\Windows\\CurrentVersion\\Run\r\n    Tender    REG_SZ    \"C:\\Apps\\Tender\\tender.exe\"\r\n";
        assert!(points_at(out, r"c:\apps\tender\tender.exe"));
        assert!(!points_at(out, r"E:\Projects\podman-desk\target\release\tender.exe"), "a moved copy");
        assert!(!points_at(out, r"C:\Apps\Tender\tender"), "a prefix is not the same exe");
    }

    #[test]
    fn registry_commands_target_the_run_value() {
        let exe = r"C:\Program Files\Tender\tender.exe";
        let add = add_args(exe);
        assert_eq!(add, ["add", RUN_KEY, "/v", "Tender", "/t", "REG_SZ", "/d", r#""C:\Program Files\Tender\tender.exe""#, "/f"]);
        assert_eq!(delete_args(), ["delete", RUN_KEY, "/v", "Tender", "/f"]);
        assert_eq!(query_args(), ["query", RUN_KEY, "/v", "Tender"]);
        assert!(RUN_KEY.starts_with("HKCU\\"));
    }

    #[test]
    fn launch_agent_keeps_a_path_with_spaces_and_ampersands_whole() {
        let p = plist("/Users/Me & You/Apps/Tender <beta>.app/Contents/MacOS/tender");
        assert!(p.contains("<string>/Users/Me &amp; You/Apps/Tender &lt;beta&gt;.app/Contents/MacOS/tender</string>"));
        assert!(p.contains("<key>RunAtLoad</key>\n  <true/>") && p.contains("<string>com.tender.app</string>"));
        assert_eq!(p.matches("<string>").count(), 2); // the label and the one program argument
        assert_eq!(plist_path("/Users/me"), PathBuf::from("/Users/me/Library/LaunchAgents/com.tender.app.plist"));
    }
}
