# Podman Desk

A small, fast, native Windows front end for the `podman` command line. No terminal needed.
Built with Rust and egui: a single ~5 MB exe, about 75 MB of memory at idle, and it only polls while the window is focused.

## Features

- **Containers**: start, stop, restart, remove, logs (follow and search), shell (bash or sh), inspect, run from an image. Compose projects and pods are grouped and expandable.
- **Live resource use**: CPU, memory, PIDs, network and disk I/O per container, per group, and as totals in the footer.
- **Images, volumes, networks, pods**: list, create, pull, remove, inspect.
- **Machines**: start, stop, create, delete.
- **System**: engine and VM details, CPU and memory meters with history, disk usage, clean-up buttons.
- **Podman update check** on launch (can be turned off in Settings).
- Dark and light themes, interface size, refresh interval, custom podman path.

## Requirements

- Windows 10/11
- [Podman](https://podman.io) installed and on your PATH (or set the path in Settings)

## Install

1. Download `podman-desk-windows.zip` from the Releases page and unzip it somewhere permanent.
2. Run `install.ps1` (right-click, Run with PowerShell) to add Start menu and Desktop shortcuts.
   Or just run `podman-desk.exe`.

## Build from source

```powershell
winget install Rustlang.Rustup Microsoft.VisualStudio.2022.BuildTools
cargo test
cargo build --release   # target\release\podman-desk.exe
```

Settings are stored in `%APPDATA%\PodmanDesk\settings.json`.

## Releasing

Push a tag and CI builds the zip and attaches it to a GitHub release:

```powershell
git tag v0.1.0
git push origin v0.1.0
```

## License

MIT
