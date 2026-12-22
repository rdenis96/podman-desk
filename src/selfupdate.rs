//! Tender's own updates: finds a newer GitHub release, installs it over this copy and starts it again.
//! Windows runs the release's Tender-Setup.exe silently. macOS swaps the Tender.app bundle in place.
//! A copy that was not installed that way (the portable zip, a build from source) only gets the release link.
use crate::podman::{self, Update};
use std::path::Path;

pub fn check() -> Result<Update, String> {
    podman::latest_release("rdenis96/tender", env!("CARGO_PKG_VERSION"))
}

/// The release page ".../releases/tag/v0.7.0" -> the asset `name` of that same release.
fn asset_url(release: &str, name: &str) -> String {
    format!("{}/{name}", release.replacen("/releases/tag/", "/releases/download/", 1))
}

#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
fn download(url: &str, to: &Path) -> Result<(), String> {
    let out = podman::curl().args(["-fsSL", "-m", "600", "-H", "User-Agent: tender", "-o"]).arg(to).arg(url)
        .output().map_err(|e| format!("the download needs curl: {e}"))?;
    if out.status.success() { Ok(()) } else { Err(format!("download failed: {}", String::from_utf8_lossy(&out.stderr).trim())) }
}

/// The installed tender.exe. Inno Setup puts its uninstaller beside it, never beside the portable copy or a dev build.
/// It is unins000.exe, or unins001.exe and up when that name was taken.
#[cfg(windows)]
fn installed() -> Option<std::path::PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let unins = |n: &str| n.len() == 12 && n.starts_with("unins") && n.ends_with(".exe");
    std::fs::read_dir(exe.parent()?).ok()?.flatten().any(|e| unins(&e.file_name().to_string_lossy().to_ascii_lowercase())).then_some(exe)
}

/// .../Tender.app/Contents/MacOS/tender -> .../Tender.app
#[cfg(target_os = "macos")]
fn installed() -> Option<std::path::PathBuf> {
    let app = std::env::current_exe().ok()?.ancestors().nth(3)?.to_path_buf();
    (app.extension()? == "app").then_some(app)
}

#[cfg(not(any(windows, target_os = "macos")))]
fn installed() -> Option<std::path::PathBuf> { None }

/// Whether Update can install by itself; otherwise the banner links to the release.
pub fn can_install() -> bool { installed().is_some() }

/// Downloads the release (its page is `url`) and arranges for it to replace this copy once Tender quits. On Ok the caller must quit:
/// a helper process waits for that, then starts the new version.
#[cfg(windows)]
pub fn install(url: &str) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    let exe = installed().ok_or("this copy of Tender was not installed with Tender-Setup.exe")?;
    let setup = std::env::temp_dir().join("Tender-Setup.exe");
    download(&asset_url(url, "Tender-Setup.exe"), &setup)?;
    // Same AppId, so the silent setup reuses the install folder and the tasks picked the first time. Paths go in env vars: no quoting.
    std::process::Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command",
            "Wait-Process -Id $env:TENDER_PID -ErrorAction SilentlyContinue; Start-Process -Wait $env:TENDER_SETUP '/VERYSILENT /SUPPRESSMSGBOXES /NORESTART'; Start-Process $env:TENDER_EXE"])
        .env("TENDER_PID", std::process::id().to_string()).env("TENDER_SETUP", &setup).env("TENDER_EXE", &exe)
        .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
        .spawn().map_err(|e| format!("could not start the installer: {e}"))?;
    Ok(())
}

#[cfg(target_os = "macos")]
pub fn install(url: &str) -> Result<(), String> {
    use std::{fs, process::Command};
    let app = installed().ok_or("this copy of Tender is not inside Tender.app")?;
    // Staged beside the app, so the swap is a rename on one volume and a folder Tender cannot write fails before anything moves.
    let stage = app.with_file_name(".tender-update");
    let _ = fs::remove_dir_all(&stage);
    fs::create_dir(&stage).map_err(|e| format!("cannot write next to {}: {e}", app.display()))?;
    let swapped = (|| {
        let zip = stage.join("tender.zip");
        download(&asset_url(url, "tender-macos.zip"), &zip)?;
        let ok = Command::new("ditto").args(["-x", "-k"]).arg(&zip).arg(stage.join("new")).status().is_ok_and(|s| s.success());
        let new = stage.join("new/Tender.app");
        if !ok || !new.is_dir() { return Err("the download did not contain Tender.app".to_string()); }
        let _ = Command::new("xattr").args(["-dr", "com.apple.quarantine"]).arg(&new).status();
        // The running copy keeps its open files after the rename.
        fs::rename(&app, stage.join("old.app")).map_err(|e| format!("cannot replace {}: {e}", app.display()))?;
        fs::rename(&new, &app).map_err(|e| { let _ = fs::rename(stage.join("old.app"), &app); format!("cannot replace {}: {e}", app.display()) })
    })();
    if let Err(e) = swapped { let _ = fs::remove_dir_all(&stage); return Err(e); }
    Command::new("sh")
        .args(["-c", r#"while kill -0 "$TENDER_PID" 2>/dev/null; do sleep 0.2; done; rm -rf "$STAGE"; open "$APP""#])
        .env("TENDER_PID", std::process::id().to_string()).env("STAGE", &stage).env("APP", &app)
        .spawn().map_err(|e| format!("installed, but could not restart Tender: {e}"))?;
    Ok(())
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn install(_: &str) -> Result<(), String> { Err("Tender cannot update itself on this system".into()) }

#[cfg(test)]
mod tests {
    #[test]
    fn asset_url_points_at_the_same_release() {
        assert_eq!(super::asset_url("https://github.com/rdenis96/tender/releases/tag/v0.7.0", "Tender-Setup.exe"),
            "https://github.com/rdenis96/tender/releases/download/v0.7.0/Tender-Setup.exe");
    }
}
