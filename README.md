# Tender

[![build](https://github.com/rdenis96/tender/actions/workflows/build.yml/badge.svg)](https://github.com/rdenis96/tender/actions/workflows/build.yml) [![release](https://img.shields.io/github/v/release/rdenis96/tender)](https://github.com/rdenis96/tender/releases/latest) [![license: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

A small, fast, native desktop front end for the **Podman, Docker and nerdctl CLIs**, for Windows and macOS. No terminal needed, and no desktop app either: the CLI alone is enough.
Docker also covers Docker Desktop, Colima, OrbStack and Rancher Desktop (moby); nerdctl also covers Finch, Rancher Desktop (containerd) and Lima.
Built with Rust and egui: a single small executable (about 5 MB), roughly 75 MB of memory at idle on Windows, and it only polls while the window is focused.

![Tender showing containers, grouped by compose project, with live CPU, memory and network use](docs/containers.png)

## Features

- **Containers**: start, stop, restart, rename, remove, logs (follow and search, with a match count), shell (bash or sh), inspect, run from an image. Compose projects and pods are grouped and expandable, and the groups you collapse stay collapsed.
  - Exit codes on stopped containers, in red only for real failures (not 0, or 137/143 from a stop).
  - **All / Running / Stopped / Failed** filters with counts. The search also matches published ports.
  - Published TCP ports open `http://localhost:<port>` in your browser.
  - **Bulk select**: tick several containers, then Start, Stop or Remove them together.
  - Start/Stop, Shell and Logs stay on the row; Restart, Info, Rename and Remove sit in its **…** menu.
- **Remove with Undo**: removing a container, image, volume or network hides it at once and offers **Undo** for 6 seconds, then removes it for real. Removing a container also removes its anonymous volumes; named volumes stay. Prune buttons still ask first.
- **Live resource use**: CPU, memory, PIDs, network and disk I/O per container, per group, and as totals in the footer.
- **Images, volumes, networks, pods**: list, create, pull, remove, inspect. Volumes show their size and how many containers use them.
- **Machines** (Podman): start, stop, create, delete. Pods and Machines show only with Podman.
- **System**: engine and VM details, CPU and memory meters with history, disk usage, clean-up buttons.
- **Connections**: pick a Docker context or Podman connection in Settings. Tender then sends every command there, without changing your terminal's default.
- **Tray icon** (Windows and macOS): the close button hides Tender to the tray. The tray menu opens it again, stops every running container, or quits. Its tooltip shows how many containers are running.
- **Start at sign-in**: an optional Settings switch, off by default.
- **Keyboard**: Ctrl+F (⌘F on macOS) jumps to the search, and Esc closes the window on top or clears the selection.
- **CLI update check** on launch (can be turned off in Settings).
- System, dark and light themes (System follows the OS), interface size, refresh interval, engine choice (Auto, Podman, Docker, nerdctl), custom CLI path.

<details>
<summary>More screenshots</summary>

![System page with VM resources, container totals and history](docs/system.png)

![Light theme](docs/containers-light.png)

</details>

## Requirements

- Windows 10/11, or macOS 11 or newer (Apple Silicon and Intel)
- One of these CLIs installed. With the engine set to Auto (the default), Tender uses the first of Podman, Docker and nerdctl that can reach its engine. It finds the CLI on your PATH (and, on macOS, in the Homebrew, official installer and Docker.app folders), or you can set its path in Settings.
  - **Podman**: Windows `winget install Podman.CLI`, macOS `brew install podman`. You also need a Podman machine (containers run inside a small VM on both systems): create one from the Machines tab, or run `podman machine init` once.
  - **Docker**: Windows `winget install Docker.DockerCLI`, macOS `brew install docker`, plus an engine to talk to: Docker Desktop, Colima, OrbStack or Rancher Desktop.
  - **nerdctl**: Rancher Desktop in containerd mode (Windows and macOS), or see [containerd/nerdctl](https://github.com/containerd/nerdctl). For Finch, set the path to `finch` in Settings.
  - **Inside WSL, no desktop app** (Windows): Docker Engine (`sudo apt install docker.io`), nerdctl or Podman installed in a WSL distro. With Auto, Tender finds a CLI in your default distro when nothing on Windows reaches an engine; for another distro set the path to a command such as `wsl -d Ubuntu docker`. WSL stops an idle distro and its containers, so Tender keeps that distro running once it starts it, also after Tender closes. The System page has **Stop WSL distro** to shut it down cleanly on demand.
- No desktop app (Podman Desktop, Docker Desktop's window) is needed. Tender just runs CLI commands for you.

## Install

### Windows

1. Download `tender-windows.zip` from the [Releases page](../../releases) and unzip it somewhere permanent.
2. Run `install.ps1` (right-click, Run with PowerShell) to add Start menu and Desktop shortcuts. Or just run `tender.exe`.

### macOS

1. Download `tender-macos.zip` from the [Releases page](../../releases), unzip it, and drag **Tender.app** to Applications.
2. The app is not signed with an Apple developer ID, so the first launch is blocked by Gatekeeper. Either right-click Tender.app and choose **Open**, or run once:

   ```sh
   xattr -dr com.apple.quarantine /Applications/Tender.app
   ```

## Build from source

You need [Rust](https://rustup.rs). On Windows also the Visual Studio Build Tools (C++ workload); on macOS the Xcode command line tools.

```sh
cargo test
cargo build --release   # target/release/tender  (tender.exe on Windows)
```

`cargo test` needs no container engine: it builds `examples/fake_engine.rs`, a stand-in CLI that answers from `tests/fixtures/<engine>.txt`, and drives the real backend against it. To cover a new command, add its `> <args>` block to the fixture.

Settings are stored in `%APPDATA%\Tender\settings.json` on Windows and `~/Library/Application Support/Tender/settings.json` on macOS. Window size and position and collapsed groups are kept next to them, in `%APPDATA%\Tender\data\app.ron` and `~/Library/Application Support/Tender/app.ron`.

Start at sign-in adds a `Tender` value under `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` on Windows, and `~/Library/LaunchAgents/com.tender.app.plist` on macOS. Turning the switch off removes it.

## Contributing

`main` is protected: nobody pushes to it directly. Please [open an issue](../../issues) for bugs and ideas, or fork the repo and send a pull request. The build (tests on Windows and macOS) must pass.

## Releasing (maintainer)

Bump `version` in `Cargo.toml`, merge that through a pull request, then push a tag. CI builds both zips and attaches them to a new GitHub release:

```sh
git tag vX.Y.Z
git push origin vX.Y.Z
```

## License

MIT
