# Prism — plan

Prism shows where a Mac's resources go: cores, memory, disk, network, ports, services and AI agent sessions. It groups them by what they are, lets you act on them, and records a small history that Claude can query.

## Principles

1. **Light first.** Prism must never be a noticeable load. Targets for `prismd`: under 0.5% of one core on average, under 40 MB of memory, and under 1 s to the first full snapshot. Every feature is measured against this.
2. **Nothing machine-specific.** No hardcoded app names, image names or paths. Every category comes from generic signals (see Classification). Known-software hints live in editable rule packs, not in code.
3. **Show cores, not percentages.** CPU is shown as cores busy ("3.4 of 15"), never as 500%.
4. **Acting is always explicit.** Every destructive action shows a preview of exactly what will happen, then logs what it did. Files go to the Trash, never `rm`.

## Architecture

```
prismd (Rust, LaunchAgent)  ── one process, always on, adaptive cadence
 ├─ sampler      libproc / mach: pids, cpu time, phys_footprint, parent, path, sockets
 ├─ docker       Engine API over the unix socket (events stream; stats only on demand)
 ├─ services     launchd / Homebrew plists, listening ports, protocol probes
 ├─ disk         one background scan (getattrlistbulk), then FSEvents incremental
 ├─ claude       ~/.claude session files + hook events + process tree
 ├─ classify     rule engine (built-in generic rules + rule packs + learned rules)
 ├─ store        SQLite (WAL), tiered rollups, ~50 MB max
 ├─ actions      kill / stop / remove / prune / trash, with preview and audit log
 └─ api          JSON-RPC over a unix socket
        ▲            ▲             ▲              ▲
   Prism.app     prism CLI     prism mcp     widgets (read a snapshot file
   (Tauri+React) (same binary)  (stdio↔socket) in the App Group container)
```

- **Adaptive cadence:** 2 s while a window or popover is visible, 10 s with only the menu bar icon, 60 s in the background. Per-process sockets are sampled at most every 10 s. Docker container stats are fetched only while the Services view is open.
- **Socket:** `~/Library/Application Support/Prism/prismd.sock`.

## Classification (generic signals, in priority order)

1. **Learned or user rules.** Things you labelled yourself, or that Claude classified on your click.
2. **Claude agent.** The executable is `claude`, or the command line runs the Claude Code package, or a hook event registered the pid. Its whole process subtree belongs to the session.
3. **Container.** The process belongs to the Docker or VM runtime. Containers are listed from the Engine API, not from processes.
4. **App.** The process lives inside a `.app` bundle, or has one as an ancestor. Helpers collapse into their app (works for any browser, Electron app and so on).
5. **Service.** It listens on a port and was started by launchd, Homebrew or a package manager. The protocol probe (Postgres, MySQL, Redis, Mongo, HTTP, SMTP…) decides the kind.
6. **Dev tooling.** It lives under a project folder (`node_modules/.bin`, `target/`, `.venv`…) or its parent is a shell in a project. Test runners, bundlers and dev servers are recognized by command-line patterns from rule packs.
7. **System.** The executable is under `/System`, `/usr/libexec`, `/usr/sbin` or `/Library/Apple`.
8. **Unclassified.** Shown with a "Classify" button that sends only the name, path and parent to Claude (via the local `claude -p`, or `ANTHROPIC_API_KEY`). The answer is saved as a learned rule.

Docker containers are grouped by the kind of service (from image metadata and the protocol probe) and flagged as leftovers when they have test-tool labels (for example testcontainers), random names with no Compose project, or have been idle past a threshold.

## Claude integration

- **Detection without setup:** the process tree gives the host app, as the nearest ancestor `.app` bundle (any terminal, editor or desktop app). `~/.claude/projects` gives session ids and working directories.
- **Hooks plugin (`plugin/`):** a shell hook adds one JSON line per event (SessionStart, SessionEnd, PostToolUse Bash) to the events file. This gives exact credit for what each session started.
- **MCP server (`prism mcp`):** tools `snapshot`, `top`, `services`, `disk`, `findings`, `history`, `act` (always needs confirmation in the app).

## Surfaces

- Menu bar icon with a load indicator and a quick popover.
- Main window: Overview, Processes, Services, Claude, Disk, History, Settings.
- Desktop widgets (WidgetKit extension in Swift, reading the snapshot file).
- CLI: `prism top | services | claude | disk | findings | kill | clean | mcp | daemon`.

## Repo layout

```
crates/prism-core   sampling, classification, models (library)
crates/prismd       daemon: loop, store, api, actions
crates/prism        CLI + MCP shim
app/                Tauri 2 + React + Vite
plugin/             Claude Code plugin (hooks + MCP config)
widgets/            Swift WidgetKit extension
rules/              built-in rule packs (TOML)
```

## Build order

1. Core sampler + classification + `prism top` (CLI) on real data.
2. Daemon with adaptive loop, SQLite store and socket API.
3. Docker, services and port probes; Claude detection.
4. Tauri app: Overview, Processes, Services, Claude (designs v4).
5. Disk indexer + Disk view; actions with preview; findings.
6. Hooks plugin + MCP server; "Classify with Claude".
7. Menu bar, widgets, signing and notarization, auto-update, LaunchAgent install.
