# Tender

A small, fast, native Windows front end for the **Podman CLI**. No terminal needed, and no Podman Desktop app either: the CLI alone is enough.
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
- The **Podman CLI** (`podman.exe`) on your PATH, or its path set in Settings. For example: `winget install Podman.CLI`.
  The official Podman Desktop app is **not** needed. Tender just runs `podman` commands for you.
- A Podman machine (on Windows containers run inside a small VM). Create one from the Machines tab, or run `podman machine init` once.

## Install

1. Download `tender-windows.zip` from the Releases page and unzip it somewhere permanent.
2. Run `install.ps1` (right-click, Run with PowerShell) to add Start menu and Desktop shortcuts.
   Or just run `tender.exe`.

## Build from source

```powershell
winget install Rustlang.Rustup Microsoft.VisualStudio.2022.BuildTools
cargo test
cargo build --release   # target\release\tender.exe
```

Settings are stored in `%APPDATA%\Tender\settings.json`.

## Releasing

Push a tag and CI builds the zip and attaches it to a GitHub release:

```powershell
git tag v0.1.0
git push origin v0.1.0
```

## License

MIT
