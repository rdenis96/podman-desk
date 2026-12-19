# Tender: multi-engine support (spec for a rewrite in another language)

This file is language-neutral. It says what Tender must do, so the app can be rebuilt in a different language or toolkit.
The current implementation is Rust + egui (repo `rdenis96/tender`, v0.2.1 released). Part of this spec is already written in Rust and is marked **[done in Rust]** / **[not done]** at the end.

## 1. What Tender is

A small, fast, memory-lean native desktop front end for a container CLI, so nobody needs the terminal.
Windows and macOS. It shells out to the CLI (`<cli> ... --format json`) on background threads; it never links an engine library and needs no desktop app, only the CLI.
Polls only the visible tab and only while the window is focused. Idle target: about 75 MB RAM, single ~5 MB executable.

Tabs: Containers (grouped by compose project / pod, expandable), Images, Volumes, Networks, Pods, Machines, System, Settings.
Per container and in the footer: CPU, memory, PIDs, net in/out, disk r/w. Logs (follow + search + copy), shell (bash else sh) in a console/Terminal, inspect, run-from-image form, pull, prune cards, update banner, Podman machine create/delete, light/dark theme, zoom, refresh interval.

## 2. The new requirement (user's words)

"can this app cover all other existing CLI alternatives for containerization, like docker CLI and any other similar you can find?"
then: "build the Docker and nerdctl backend ... I want all the tools you could cover to be implemented, only those you recommend and are most used in industry."

### Engines to support (decided)

| Engine | CLI | Also covers |
|---|---|---|
| Podman | `podman` | (existing) |
| Docker | `docker` | Docker Desktop, Colima, OrbStack, Rancher Desktop (moby mode): they expose a `docker` CLI and set a Docker context |
| nerdctl | `nerdctl` | Finch (`finch`), Rancher Desktop (containerd mode), Lima |

Deliberately NOT supported (reasons given to the user): Apple `container` (macOS 26 only, little adoption), Buildah/Skopeo (build/copy tools, not runtimes), `ctr`/`crictl`/Incus/LXC (low-level or different model).

Docker and nerdctl share one backend (same commands and near-identical JSON). Podman keeps its own.

## 3. Behaviour

1. **Engine setting**: Auto (default) | Podman | Docker | nerdctl. Stored in settings.
2. **Auto detection** (off the UI thread; the UI shows "Looking for a container engine…" meanwhile):
   - If a custom executable path is set, its file stem decides (`docker`, `nerdctl`, `podman`; `finch` means nerdctl).
   - Else try Podman, Docker, nerdctl in that order: first one whose `--version` works AND whose `ps` succeeds. If none reach an engine, the first installed one. If none installed, Podman (so the "install it" hint shows).
3. **Custom executable path** (Settings): applies to the active engine. Switching engine explicitly clears it.
4. **macOS binary search**: GUI apps get a bare PATH, so also search `/opt/homebrew/bin`, `/usr/local/bin`, `/opt/podman/bin`, `/Applications/Docker.app/Contents/Resources/bin`, and prepend them to the child PATH.
5. **Tabs**: Pods and Machines only when the engine is Podman. If the current tab disappears, go to Containers.
6. **Wording follows the engine**: banners, settings section title, update text, "(done)" status line, "not found" message, About text ("Podman, Docker and nerdctl").
7. **First-run banners**:
   - CLI not installed: message with install hint + "Open Settings" + weak line "Tender works with Podman, Docker and nerdctl. Pick one in Settings."
   - Engine unreachable: Podman gets "Start default machine" and "New machine"; Docker/nerdctl get "Start Docker Desktop, Colima or OrbStack, then Refresh" style text and a Refresh button.
   - Install hints: Podman `winget install Podman.CLI` / `brew install podman`; Docker `winget install Docker.DockerCLI` (plus an engine) / `brew install docker`; nerdctl: link to github.com/containerd/nerdctl.
8. **System page**: Docker and nerdctl report totals only (no free memory, no CPU load, no uptime). So when `memAvailable` is absent show plain rows (CPU cores, total memory) instead of meters; title "VM resources" becomes "Engine resources". Engine row shows the engine name and its version.
9. **Update check** (once per launch, setting `check_updates`): latest GitHub release vs `<cli> --version`. Repos: Podman `containers/podman`, Docker `moby/moby`, nerdctl `containerd/nerdctl`. **Verify the moby/moby tag format before trusting it.** Update button: Windows winget `Podman.CLI` / `Docker.DockerCLI`, nerdctl none (console shows where to get it); macOS `brew upgrade <cli>`. Docker Desktop itself updates from its own menu.
10. **Network remove button hidden** for built-in networks: `podman`, `bridge`, `host`, `none`, `nat`.
11. Switching engine clears cached data, stats and history, resets errors, refreshes now. Known tolerated race: an in-flight fetch from the old engine can land once after a switch.

## 4. Commands per engine

Same for all: `start stop restart rm -f <id>`, `logs --tail 500 -t <id>` (stdout and stderr merged by timestamp), `exec -it <id> sh -c 'command -v bash && exec bash || exec sh'` (after a probe `exec <id> sh -c true` so a missing shell gives a readable error), `inspect <id>`, `image inspect <id>`, `rmi <name>`, `pull`, `run -d [--name] [-p] [-e] [-v] image`, `volume create/rm`, `network create/rm`, `container prune -f`, `image prune -a -f`, `volume prune -f`.

Podman only: `pod ps/stop/start/rm -f`, `machine list/start/stop/rm -f/init`.

Data calls:

| View | Podman | Docker / nerdctl |
|---|---|---|
| Containers | `ps -a --format json` | `ps -a --no-trunc --format '{{json .}}'` (one JSON object per line) |
| Images | `images --format json` | `images --no-trunc --format '{{json .}}'` |
| Volumes | `volume ls --format json` | `volume ls --format '{{json .}}'` |
| Networks | `network ls --format json` | `network ls --format '{{json .}}'` + one `network inspect <all names>` for subnets |
| Stats | `stats --no-stream --format json` | `stats --no-stream --format '{{json .}}'` |
| System | `info --format json`, `system df --format json` | `info --format '{{json .}}'`, `system df --format '{{json .}}'` (nerdctl has no `system df`: show an empty table, not an error) |

Use `{{json .}}` rather than `--format json` for Docker: older versions lack the alias.

## 5. Normalised model (what the UI reads)

Translate each engine's output into these fields once, in a backend layer; the screens never see engine-specific JSON.

- **Container**: `id` (full), `name`, `image`, `state` (running/exited/created/paused/...), `created` (unix s), `started` (unix s, 0 if not running), `ports[{host, container}]` (deduplicated), `labels{}`, `pod` (Podman only).
  Group key: label `io.podman.compose.project`, else `com.docker.compose.project`, else pod name. A group of one is shown as a plain container.
- **Image**: `id` (no `sha256:` prefix), `names[]` (all tags merged: Docker emits one row per tag, show one row per image), `size` bytes, `created`.
- **Volume**: `name`, `driver`, `mountpoint`.
- **Network**: `name`, `driver`, `subnet?`.
- **Stat** (keyed by 12-char container id): `cpu %`, `mem`, `mem_limit`, `mem %`, `net_in/out`, `block_r/w`, `pids`.
- **Info**: `cpus`, `mem_total`, `mem_available?`, `swap?`, `runtime`, `cgroup`, `os`, `arch`, `kernel`, `store_path`.
- **Df row**: `type`, `active`, `total`, `raw_size`, `reclaimable`.

### Docker quirks the backend must handle (recorded from Docker CLI 29.10)

- `CreatedAt` is `"2026-12-15 21:41:59 +0200 EET"` (not ISO). Also accept `2026-12-15T21:41:59.123Z` and `...+02:00` (nerdctl). Parse date, time, offset; ignore the zone name.
- No start time in `ps`: derive from `Status` text: `Up 3 hours`, `Up About an hour`, `Up Less than a second`, `Up 2 days (healthy)`, `Up 5 minutes (Paused)`. Units: second, minute, hour, day, week, month, year.
- nerdctl `ps` may have no `State`: derive from `Status` (`Up…` running or paused, `Exited…` exited, `Created…` created).
- `Ports` is a string: `127.0.0.1:5432->5432/tcp, [::]:5432->5432/tcp, 8080/tcp`. Keep entries with `->`, take the host port after the last `:`, merge IPv4/IPv6 duplicates. Port ranges are skipped.
- `Labels` is a string `k=v,k=v` (a comma inside a value breaks it; acceptable, only compose labels matter).
- `Names` is a string, possibly comma-separated links; take the first, strip a leading `/`.
- `Size` strings: `479MB` (decimal) and nerdctl `479.6 MiB` (binary). Units kB/MB/GB/TB are 1000-based, KiB/MiB/GiB/TiB 1024-based.
- Stats: fields `ID, CPUPerc ("0.32%"), MemUsage ("50.21MiB / 15.47GiB"), MemPerc, NetIO ("53.7kB / 6.61kB"), BlockIO, PIDs`.
- `info` fields: `NCPU, MemTotal, DefaultRuntime, CgroupVersion, OperatingSystem, OSVersion, Architecture, KernelVersion, DockerRootDir, ServerVersion`.
- `system df` lines: `Type ("Images","Containers","Local Volumes","Build Cache"), TotalCount, Active, Size ("2.173GB"), Reclaimable ("648.4MB (29%)")`.
- Docker CLI against Podman's Docker-compatible pipe works too (used here for testing: `docker -H npipe:////./pipe/podman-ft-machine ...`).

### Sample recorded lines (use as test fixtures)

```
ps:     {"CreatedAt":"2026-12-19 11:33:53 +0200 EET","ID":"d6d2349368cc","Image":"localhost/food-tracker-collector:latest","Labels":"com.docker.compose.project=foodtracker,com.docker.compose.service=collector","Names":"food-tracker-collector","Ports":"127.0.0.1:5432->5432/tcp","State":"running","Status":"Up 2 hours"}
stats:  {"BlockIO":"15.6MB / 28.7kB","CPUPerc":"0.00%","ID":"d6d2349368cc","MemPerc":"0.06%","MemUsage":"8.809MiB / 15.47GiB","Name":"food-tracker-collector","NetIO":"53.7kB / 6.61kB","PIDs":"1"}
image:  {"CreatedAt":"2026-11-24 06:30:34 +0200 EET","ID":"27aa017e1766","Repository":"postgres","Size":"479MB","Tag":"17"}
volume: {"Driver":"local","Mountpoint":"/var/lib/.../_data","Name":"1fb142c7...","Scope":"local"}
network:{"CreatedAt":"...","Driver":"bridge","ID":"2f259bab93aa","Name":"bridge","Scope":"local"}
df:     {"Active":"2","Reclaimable":"648.4MB (29%)","Size":"2.173GB","TotalCount":"14","Type":"Images"}
```

Tests to keep in any language: time parsing (incl. offsets), uptime text, container normalisation (ports merged, compose label, created), image tag merging, stats mapping, engine-from-path, version compare, Podman machine init args validation, mac Terminal quoting.

## 6. Settings file

JSON at `%APPDATA%\Tender\settings.json` (Windows), `~/Library/Application Support/Tender/settings.json` (macOS), `$XDG_CONFIG_HOME` or `~/.config` elsewhere.
Keys: `dark` (bool), `zoom` (0.7 to 2.0), `refresh` (seconds, 0 = off), `check_updates` (bool), `engine` ("auto"|"podman"|"docker"|"nerdctl"), `path` (custom executable, "" = find it). Saved on every change. No backward compatibility with older versions is wanted: this is the first version of the format ("treat the new name as the first version").

## 7. Constraints that must carry over to any rewrite

- Windows: child processes with CREATE_NO_WINDOW; shell opens with CREATE_NEW_CONSOLE (no cmd.exe, paths with spaces work); `curl.exe` for the update check; open URLs only if `https://github.com/` and no shell metacharacters.
- macOS: universal binary (arm64 + x86_64), `Tender.app` with icon, ad-hoc signed, not notarized (README explains right-click Open / `xattr -dr com.apple.quarantine`). Terminal via `osascript` with careful quoting. The macOS runtime has never been run on real hardware (CI only builds and tests it).
- Repo is public; `main` is protected (PR required, checks `windows` and `macos` must pass, no force push, admins included); tags `v*` protected from deletion/rewrite; commit email must be the GitHub no-reply address. Releases are created by CI when a `v*` tag is pushed (zips `tender-windows.zip`, `tender-macos.zip`).
- Test only with throwaway `demo-*` / `pd-*` containers. Never touch the user's real `food-tracker-db`, `food-tracker-collector`, their images/volumes, or the Podman machine `ft-machine`.
- Reply to the user only in Romanian or English.

## 8. Build state (Rust, uncommitted, on `main` working tree)

**[done in Rust, verified]** `cargo test` (12 pass), clippy clean, release build (5.7 MB).
- `src/docker.rs`, `src/podman.rs`: translation layer, engine switch, detection, per-engine hints and update repos. moby/moby tags look like `docker-v29.10.2`; `parse_version` reads them (tested).
- `src/main.rs`: settings keys `engine` and `path`, engine picker and path field, Auto detection in the background with a "Looking for a container engine…" state, update check started once the engine is known, Pods/Machines only for Podman, per-engine banners and wording, `"{cli} {args} (done)"` status.
- `src/views.rs`: no Remove on built-in networks; System page shows plain rows titled "Engine resources" when free memory is not reported.
- README and Cargo description name Podman, Docker and nerdctl.
- GUI checked on Windows with the winget Docker CLI 29.10.2 against Podman's Docker-compatible pipe: containers, stats, System, Networks, Settings, Auto fallback, switch back to Podman.

**[not done]** version bump, PR, CI, tag, release.
Unverified by design: nerdctl and Finch output, macOS on real hardware.
