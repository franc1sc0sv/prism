# Prism

See where your Mac's resources go: processes, apps, AI agent sessions, ports,
Docker containers, databases and history, in one light native window.

- CPU is shown in **cores**, never as percentages over 100%.
- Memory is broken down by what is actually holding it.
- Ports are grouped by the app, container or dev server behind them.
- Every action previews first. Stopping a process also stops everything it started.
- Prism's own background service exits with the app and leaves nothing behind.

## Layout

| Path | What it is |
| --- | --- |
| `crates/prism-core` | Sampler, classifier, ports, Docker client, snapshots |
| `crates/prism` | `prism` CLI and daemon (JSON lines over a unix socket) |
| `app` | Tauri 2 + React app |

## Build

Requires macOS, Rust and pnpm.

```sh
cargo build --profile fast -p prism
cp target/fast/prism app/src-tauri/binaries/prism-aarch64-apple-darwin
cd app && pnpm install && pnpm build
cd src-tauri && cargo build --profile fast --features custom-protocol
```

## Test

```sh
cargo test            # core, daemon lifecycle and actions (macOS)
cd app && pnpm test   # frontend model, treemap and ports
```

## License

MIT
