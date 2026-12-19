# Tender

[![build](https://github.com/rdenis96/tender/actions/workflows/build.yml/badge.svg)](https://github.com/rdenis96/tender/actions/workflows/build.yml) [![release](https://img.shields.io/github/v/release/rdenis96/tender)](https://github.com/rdenis96/tender/releases/latest) [![license: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

A small, fast, native desktop front end for the **Podman CLI**, for Windows and macOS. No terminal needed, and no Podman Desktop app either: the CLI alone is enough.
Built with Rust and egui: a single small executable (about 5 MB), roughly 75 MB of memory at idle on Windows, and it only polls while the window is focused.

![Tender showing containers, grouped by compose project, with live CPU, memory and network use](docs/containers.png)

## Features

- **Containers**: start, stop, restart, remove, logs (follow and search), shell (bash or sh), inspect, run from an image. Compose projects and pods are grouped and expandable.
- **Live resource use**: CPU, memory, PIDs, network and disk I/O per container, per group, and as totals in the footer.
- **Images, volumes, networks, pods**: list, create, pull, remove, inspect.
- **Machines**: start, stop, create, delete.
- **System**: engine and VM details, CPU and memory meters with history, disk usage, clean-up buttons.
- **Podman update check** on launch (can be turned off in Settings).
- Dark and light themes, interface size, refresh interval, custom podman path.

<details>
<summary>More screenshots</summary>

![System page with VM resources, container totals and history](docs/system.png)

![Light theme](docs/containers-light.png)

</details>

## Requirements

- Windows 10/11, or macOS 11 or newer (Apple Silicon and Intel)
- The **Podman CLI** installed. Tender finds it on your PATH (and, on macOS, in the Homebrew and official installer folders), or you can set its path in Settings.
  - Windows: `winget install Podman.CLI`
  - macOS: `brew install podman`
- The official Podman Desktop app is **not** needed. Tender just runs `podman` commands for you.
- A Podman machine (containers run inside a small VM on both systems). Create one from the Machines tab, or run `podman machine init` once.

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

Settings are stored in `%APPDATA%\Tender\settings.json` on Windows and `~/Library/Application Support/Tender/settings.json` on macOS.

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
