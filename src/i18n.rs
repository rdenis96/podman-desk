//! The interface's own text, looked up by its English wording: English needs no file, and anything not yet
//! translated stays English. Engine output (errors, logs, names) is shown as the CLI printed it and never comes here.
//!
//! To add a language: create `lang/<code>.txt` (the code the OS reports, e.g. `de`), one `English = Translation`
//! per line (`#` starts a comment, `{name}` placeholders must be kept), and add it to `LANGS`.
//! `cargo test texts_to_translate -- --ignored --nocapture` prints every text to translate.
use std::collections::HashMap;
use std::sync::RwLock;

/// (code, name shown in Settings, file contents). English is built in and not listed.
pub const LANGS: &[(&str, &str, &str)] = &[];

static TABLE: RwLock<Option<HashMap<&'static str, &'static str>>> = RwLock::new(None);

fn parse(file: &'static str) -> HashMap<&'static str, &'static str> {
    file.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#'))
        .filter_map(|l| l.split_once(" = ")).map(|(k, v)| (k.trim(), v.trim())).collect()
}

/// Settings value -> active language: "auto" follows the OS, "en" or an unknown code is English.
pub fn set(choice: &str) {
    let table = if LANGS.is_empty() { None } else {
        let code = if choice == "auto" { os_language() } else { choice.to_string() };
        LANGS.iter().find(|l| l.0 == code).map(|l| parse(l.2))
    };
    *TABLE.write().unwrap() = table;
}

/// The active language's wording for an English text.
pub fn t(english: &str) -> &str {
    TABLE.read().unwrap().as_ref().and_then(|m| m.get(english).copied()).unwrap_or(english)
}

/// Puts the values into a template's `{name}` placeholders (a translation may reorder them).
pub fn fill(template: &str, args: &[(&str, String)]) -> String {
    args.iter().fold(template.to_string(), |s, (k, v)| s.replace(&format!("{{{k}}}"), v))
}

/// `tf!("Remove container {name}?", name = n)`: translated `format!` with named placeholders only.
macro_rules! tf {
    ($s:literal $(, $k:ident = $v:expr)* $(,)?) => { $crate::i18n::fill($crate::i18n::t($s), &[$((stringify!($k), ($v).to_string())),*]) };
}
pub(crate) use tf;

/// "ro-RO", "en_US.UTF-8", "\"de-DE\"" -> "ro", "en", "de".
fn code_of(locale: &str) -> String {
    locale.split(|c: char| !c.is_ascii_alphabetic()).find(|w| !w.is_empty()).unwrap_or("").to_ascii_lowercase()
}

/// The language the OS shows its own interface in (not the region used for dates and numbers).
fn os_language() -> String {
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        unsafe extern "system" { fn GetUserPreferredUILanguages(flags: u32, num: *mut u32, buf: *mut u16, len: *mut u32) -> i32; }
        let (mut num, mut len, mut buf) = (0u32, 256u32, [0u16; 256]);
        // MUI_LANGUAGE_NAME (0x8): names like "en-US", as a list ending in two NULs.
        if unsafe { GetUserPreferredUILanguages(0x8, &mut num, buf.as_mut_ptr(), &mut len) } != 0 {
            let first = buf.split(|&c| c == 0).next().unwrap_or(&[]);
            return code_of(&String::from_utf16_lossy(first));
        }
    }
    #[cfg(target_os = "macos")]
    if let Ok(o) = std::process::Command::new("defaults").args(["read", "-g", "AppleLanguages"]).output() {
        return code_of(&String::from_utf8_lossy(&o.stdout));
    }
    std::env::var("LANG").map(|l| code_of(&l)).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lookup_falls_back_to_english_and_fills_placeholders() {
        *TABLE.write().unwrap() = Some(parse("# test\nRemove = Șterge\nRemove container {name}? = Containerul {name} se șterge?\n"));
        assert_eq!(t("Remove"), "Șterge");
        assert_eq!(t("Not translated"), "Not translated");
        let n = "web";
        assert_eq!(tf!("Remove container {name}?", name = n), "Containerul web se șterge?");
        set("en");
        assert_eq!(t("Remove"), "Remove");
        assert_eq!(tf!("{a} of {b}", a = 1, b = 2), "1 of 2");
    }

    #[test]
    fn os_language_is_a_code() {
        assert_eq!((code_of("ro-RO"), code_of("en_US.UTF-8"), code_of("(\n    \"de-DE\",\n)")), ("ro".into(), "en".into(), "de".into()));
        let c = os_language();
        if cfg!(any(windows, target_os = "macos")) { assert!((2..=3).contains(&c.len()) && c.chars().all(|c| c.is_ascii_lowercase()), "{c:?}"); }
    }

    /// Every text wrapped in t("...") or tf!("...") in src, for starting a new `lang/<code>.txt`.
    #[test]
    #[ignore]
    fn texts_to_translate() {
        let mut seen = std::collections::BTreeSet::new();
        for f in ["main.rs", "views.rs", "podman.rs", "tray.rs", "login.rs"] {
            let src = std::fs::read_to_string(format!("{}/src/{f}", env!("CARGO_MANIFEST_DIR"))).unwrap();
            for open in ["t(\"", "tf!(\""] {
                for (i, _) in src.match_indices(open) {
                    // Skip get(", assert(" and the like: t must stand alone.
                    if src[..i].chars().next_back().is_some_and(|c| c.is_alphanumeric() || c == '_') { continue; }
                    let rest = &src[i + open.len()..];
                    if let Some(end) = rest.find('"') { seen.insert(rest[..end].to_string()); }
                }
            }
        }
        for s in seen { println!("{s} = "); }
    }
}
