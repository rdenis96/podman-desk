# Tender

[![build](https://github.com/rdenis96/tender/actions/workflows/build.yml/badge.svg)](https://github.com/rdenis96/tender/actions/workflows/build.yml) [![security audit](https://github.com/rdenis96/tender/actions/workflows/audit.yml/badge.svg)](https://github.com/rdenis96/tender/actions/workflows/audit.yml) [![release](https://img.shields.io/github/v/release/rdenis96/tender)](https://github.com/rdenis96/tender/releases/latest) [![license: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

**A small, fast desktop app for managing containers with the Podman, Docker or nerdctl CLI, on Windows and macOS.**

You don't need a terminal, and you don't need Podman Desktop or Docker Desktop. If the CLI is installed, Tender works.

- **Small**: one native executable of about 7 MB, written in Rust with [egui](https://github.com/emilk/egui).
- **Light**: about 80 MB of memory on Windows. It reloads the open page only while its window is focused. In the background it asks for the container list at most every 30 seconds.
- **Works with your engine**: Podman, Docker (including Docker Desktop, Colima, OrbStack and Rancher Desktop in moby mode) and nerdctl (including Finch, Lima and Rancher Desktop in containerd mode).
- **Free and open source** under the MIT license.

![Tender showing containers grouped by compose project, with live CPU, memory and network use](docs/containers.png)

## Contents

- [Download and install](#download-and-install)
- [Requirements](#requirements)
- [Features](#features)
- [Privacy and network access](#privacy-and-network-access)
- [Where Tender keeps its files](#where-tender-keeps-its-files)
- [Build from source](#build-from-source)
- [Contributing](#contributing)
- [License](#license)

## Download and install

Get the latest version from the **[Releases page](https://github.com/rdenis96/tender/releases/latest)**.

### Windows 10 / 11

Download **[Tender-Setup.exe](https://github.com/rdenis96/tender/releases/latest/download/Tender-Setup.exe)** and run it. It installs for your user only, so it needs no admin rights. It adds Tender to the Start menu (and, if you tick the box, the Desktop), and you can remove it from **Settings > Apps** like any other app.

The installer is not code-signed, so Windows SmartScreen may warn the first time. Choose **More info**, then **Run anyway**.

Prefer no installer? Download `tender-windows.zip`, unzip it to a folder you'll keep, and run `tender.exe`. Optionally, right-click `install.ps1` and choose **Run with PowerShell** to add Start menu and Desktop shortcuts.

### macOS 11 or newer (Apple Silicon and Intel)

The easiest way is one line in Terminal. It downloads the latest Tender into Applications and opens it, with no security prompts:

```sh
curl -fsSL https://raw.githubusercontent.com/rdenis96/tender/main/install.sh | sh
```

The script is short, so you can [read it first](install.sh).

Or download **[Tender.dmg](https://github.com/rdenis96/tender/releases/latest/download/Tender.dmg)**, open it, and drag **Tender** onto **Applications**. The app is not signed with a paid Apple developer ID, so macOS blocks the first launch. To allow it:

1. Try to open Tender once, and close the warning.
2. Open **System Settings > Privacy & Security**, scroll down to the message about Tender, and click **Open Anyway**.

Or run this once in Terminal instead:

```sh
xattr -dr com.apple.quarantine /Applications/Tender.app
```

### Updating

From version 0.7.0, Tender checks for a new version when it starts. When one is out, a banner offers **Update**, which downloads it, installs it and restarts Tender. This works for the Windows installer and for the macOS app in Applications. You can turn the check off in Settings.

To update by hand, or from 0.6.0 and older, run the installer again: `Tender-Setup.exe` on Windows, or the `curl` line on macOS. It closes a running Tender first, also one in the tray. Your settings stay as they are, because they are stored separately. With the zip or the DMG, replace the old app with the new one.

## Requirements

Tender needs **one** of these CLIs. With the engine set to **Auto** (the default), it uses the first of Podman, Docker and nerdctl that can reach a running engine. It looks on your `PATH` (and on macOS also in the Homebrew, official installer and Docker.app folders). You can also set the engine and the CLI path yourself in Settings.

| Engine | Windows | macOS | Notes |
|---|---|---|---|
| **Podman** | `winget install Podman.CLI` | `brew install podman` | Containers run in a small VM. Create one from Tender's **Machines** tab, or run `podman machine init` once. |
| **Docker** | `winget install Docker.DockerCLI` | `brew install docker` | Also needs an engine: Docker Desktop, Colima, OrbStack or Rancher Desktop. |
| **nerdctl** | Rancher Desktop (containerd mode) | Rancher Desktop (containerd mode) | Or see [containerd/nerdctl](https://github.com/containerd/nerdctl). For Finch, set the CLI path to `finch` in Settings. |

### Using an engine inside WSL (Windows, no desktop app)

You can run Docker Engine (`sudo apt install docker.io`), Podman or nerdctl inside a WSL distro:

- With **Auto**, Tender finds a CLI in your default distro when nothing on Windows reaches an engine.
- For another distro, set the CLI path to a command such as `wsl -d Ubuntu docker`.
- WSL stops idle distros, and their containers with them. So once Tender starts a distro it keeps it running, also after Tender closes. Use **Stop WSL distro** on the System page to shut it down cleanly.

## Features

### Containers

- Start, stop, restart, pause, resume, rename and remove. Each container offers only what its state allows.
- **Run** a new container from an image, with a name, ports, environment, volumes, network, restart policy and command. When the engine refuses it, the form comes back with what you typed and the reason.
- **Logs**: follow, search with highlighted matches, timestamps, and up to 5000 lines. Also open a shell (bash or sh) or inspect the container.
- A label marks what needs attention: **Unhealthy** (from the health check), **Paused** and **Restarting**.
- Compose projects and pods are grouped and can be collapsed. Tender remembers which groups you collapsed.
- **All / Running / Stopped / Failed** filters with counts. The search also matches published ports.
- Stopped containers show their exit code, in red only for real failures (not 0, and not 137/143 from a normal stop).
- Click a published TCP port to open it in your browser, on `localhost` or on the remote host you are connected to.
- **Bulk select**: tick several containers, then start, stop, resume or remove them together.
- **Live resource use**: CPU, memory, PIDs, network and disk I/O per container, per group, and as totals.

### Images, volumes, networks, pods and machines

- List, create, pull, remove and inspect images, volumes and networks. A pull shows its progress and can be cancelled.
- Volumes show their size and how many containers use them.
- **Pods** and **Machines** (start, stop, create, delete) appear when the engine is Podman.

### Safe removal with Undo

Removing a container, image, volume or network hides it at once and shows **Undo** for 6 seconds. Only then is it really removed. Removing a container also removes its anonymous volumes. Named volumes are kept. The clean-up buttons always ask first.

### System page

Engine and VM details, CPU and memory meters with history, and disk usage. Clean-up buttons remove stopped containers, unused images, networks and volumes, and the build cache, and tell you how much space that freed.

### Connections

Pick a Docker context or Podman connection in Settings. Tender sends every command there, without changing the default your terminal uses.

### Comfort

- **Tray icon** (Windows and macOS): closing the window hides Tender to the tray. From the tray menu you can open it again, stop every running container, or quit. The tooltip shows how many containers are running. With an engine inside WSL that number stays as it was while Tender is hidden, because asking could start a distro you shut down.
- **Start at sign-in**: an optional switch in Settings, off by default.
- **Keyboard**: <kbd>Ctrl</kbd>+<kbd>F</kbd> (<kbd>⌘</kbd>+<kbd>F</kbd> on macOS) jumps to the search. <kbd>F5</kbd> or <kbd>Ctrl</kbd>+<kbd>R</kbd> (<kbd>⌘</kbd>+<kbd>R</kbd>) reloads the page. <kbd>Esc</kbd> closes the dialog or window on top, or clears the selection. <kbd>Tab</kbd> moves between the buttons and shows where you are.
- **Themes**: System (follows the OS), dark and light. Interface size and refresh interval are adjustable.
- **Update check** on launch for Tender and your CLI, which you can turn off in Settings. When a new Tender is out, its Update button downloads it, installs it and restarts Tender. This works for the Windows installer and the macOS app. The portable zip gets a link to the release instead.

<details>
<summary>More screenshots</summary>

![System page with engine details, VM CPU and memory meters, and live container totals](docs/system.png)

![Light theme](docs/containers-light.png)

</details>

## Privacy and network access

Tender has no telemetry, no account and no analytics. It only:

- runs your container CLI on your computer (or in WSL), exactly as you would in a terminal.
- once per launch, if the update check is on, asks the GitHub API for the latest release of Tender (`rdenis96/tender`) and of your CLI (`containers/podman`, `moby/moby` or `containerd/nerdctl`). This uses `curl` over HTTPS only. A new Tender is downloaded from its GitHub release only when you click Update. Turn the check off in Settings to make Tender fully offline.
- opens links in your browser only when you click them: published ports and GitHub release pages.

## Where Tender keeps its files

| | Windows | macOS |
|---|---|---|
| Settings | `%APPDATA%\Tender\settings.json` | `~/Library/Application Support/Tender/settings.json` |
| Window size, position, collapsed groups | `%APPDATA%\Tender\data\app.ron` | `~/Library/Application Support/Tender/app.ron` |
| Start at sign-in (only when switched on) | `Tender` value under `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` | `~/Library/LaunchAgents/com.tender.app.plist` |

To uninstall on Windows, remove Tender from **Settings > Apps** (with the zip, delete its folder). On macOS, turn off Start at sign-in if you turned it on, then delete Tender.app. To also remove your settings, delete the files above.

## Build from source

You need [Rust](https://rustup.rs) (stable). On Windows you also need the Visual Studio Build Tools with the C++ workload, and on macOS the Xcode command line tools.

```sh
git clone https://github.com/rdenis96/tender.git
cd tender
cargo test
cargo build --release   # produces target/release/tender (tender.exe on Windows)
```

`cargo test` needs no container engine. It builds `examples/fake_engine.rs`, a stand-in CLI that answers from `tests/fixtures/<engine>.txt`, and runs the real backend against it. To cover a new command, add its `> <args>` block to the fixture.

## Contributing

Bug reports, ideas and pull requests are welcome.

- **Found a bug or have an idea?** [Open an issue](https://github.com/rdenis96/tender/issues). For bugs, include your OS, the engine and its version (`podman --version`, `docker --version` or `nerdctl --version`), and what you expected to happen.
- **Want to change code?** Fork the repo and open a pull request against `main`. The CI build (tests on Windows and macOS) must pass. `main` is protected, so all changes go through pull requests.
- **Want to translate Tender?** The interface is English today and ready for translations: see the instructions at the top of [`src/i18n.rs`](src/i18n.rs).
- **Found a security issue?** Please report it privately through [GitHub security advisories](https://github.com/rdenis96/tender/security/advisories/new), not in a public issue.

<details>
<summary>Releasing (maintainers)</summary>

Bump `version` in `Cargo.toml` (and `Cargo.lock`), merge that through a pull request, then tag the merged commit on `main`. CI builds `Tender-Setup.exe`, `tender-windows.zip`, `Tender.dmg` and `tender-macos.zip` and attaches them to a new GitHub release, which the in-app update check then finds:

```sh
git tag vX.Y.Z
git push origin vX.Y.Z
```

</details>

## License

[MIT](LICENSE). Tender is an independent project and is not affiliated with Podman, Docker, containerd or Rancher.
