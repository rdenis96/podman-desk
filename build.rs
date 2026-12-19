fn main() {
    // Embeds icon.ico as the exe icon (taskbar, Explorer, shortcut).
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        winresource::WindowsResource::new().set_icon("icon.ico").compile().unwrap();
    }
}
