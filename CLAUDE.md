# Prism: notes for agents

Prism shows where a Mac's resources go. It is a Rust daemon and CLI plus a Tauri 2 + React app.
The repo is public (MIT) at github.com/franc1sc0sv/prism. Read `README.md` for the layout
and `PLAN.md` for the design principles.

## Rules

- **No personal data in git.** Snapshots, session recordings, screenshots and audit notes
  contain process names, paths and client project names. Keep them in the git-ignored
  places: `app/public/sample-*.json` and `audit/`. Delete screenshots after looking at them.
- **Do not run `cargo fmt`.** The code is not rustfmt-formatted, and running it reflows
  about 18 unrelated files. Match the style around your edit instead.
- **No attribution lines in commits.** Commit and push to `main` only when the user asks.
- CPU is shown in cores (1.0 = one full core), never in percent. Memory is binary GB, like
  Activity Monitor. Disk is decimal GB, like Finder.
- Every action shows a preview first and needs `"confirm": true` to run. Prism never
  acts on its own.

## Machines

- **Mac (this machine):** runs cargo, the Rust tests, Playwright e2e and the app.
  `app/node_modules` is *not* installed here.
- **PC (Windows + WSL), reached through Tandem:** builds the frontend. Open a tunnel with
  `tunnel_open` (project `prism`), then:
  1. `files_put` `app/src` to `C:\Users\PC\AppData\Local\Temp\prism-src`.
  2. `exec` `wsl.exe -e bash -lc "<script>"` with this script:
     ```sh
     export PATH=$HOME/tools/node-v22.23.4-linux-x64/bin:$PATH
     W=/mnt/c/Users/PC/AppData/Local/Temp
     rsync -rlpDc --delete $W/prism-src/ ~/build/prism/app/src/
     cd ~/build/prism/app && pnpm -s test && pnpm -s typecheck && pnpm -s build
     rm -rf $W/prism-dist && cp -r dist $W/prism-dist && echo BUILD_OK
     ```
  3. `files_get` `C:\Users\PC\AppData\Local\Temp\prism-dist` to `/tmp/prism-dist-new`,
     then replace `app/dist` with it. Close the tunnel when done.

  If `app/package.json` dependencies change, copy it and `pnpm-lock.yaml` to
  `~/build/prism/app` too and run `pnpm install` there.

## Build and run the app

```sh
cargo build --profile fast -p prism                                    # CLI + daemon
cargo build --profile fast -p prism-app --features custom-protocol    # app, UI embedded
```

- **`--features custom-protocol` is required.** Without it the app loads
  `http://localhost:1420` (the dev server) and the window is blank. After replacing
  `app/dist`, touch `app/src-tauri/src/main.rs` so the new UI is embedded.
- The app starts its own daemon (`target/fast/prism daemon --parent <app pid>`). The daemon
  exits with the app.
- Launch the app detached, so it survives the end of the agent's shell:
  ```sh
  cd ~/projects/prism && python3 -c 'import subprocess; subprocess.Popen(["./target/fast/prism-app"], stdin=subprocess.DEVNULL, stdout=open("/tmp/prism-app.log","a"), stderr=subprocess.STDOUT, start_new_session=True)'
  ```
  Restarting it means `pkill -f target/fast/prism-app` first.
- To look at the window: activate it with `NSRunningApplication(processIdentifier:)` in a
  small Swift script, get its window number from `CGWindowListCopyWindowInfo`, then
  `screencapture -x -o -l <id> file.png`. `osascript` UI scripting is not allowed here.

## Tests

```sh
cargo test --workspace --no-fail-fast       # Rust, macOS only
cd app/e2e && pnpm test                     # Playwright: builds bins, throwaway HOME
```

- Do not run the Rust tests under `nice`: macOS keeps niced work off the performance
  cores, and the CPU tests fail.
- `crates/prism/tests/sessions.rs` measures CPU contention, so it needs a quiet Mac.
  `work_saturating_the_mac_slows_a_session_and_is_named_as_the_cause` fails while other
  heavy work runs, with or without your change. Check the load (`prism top`) and
  compare against `HEAD` before you blame your change.
- The e2e setup fails the run if any test process is left behind.

## Talking to the daemon

The socket is `~/Library/Application Support/Prism/prismd.sock`. It takes one JSON line
per request: `{"id":1,"method":"snapshot"|"history"|"act"|...,"params":{...}}`.
For actions, send `params` `{"action":"docker-release"}` to get the preview, then add
`"confirm":true` to run it. Every action run is appended to `actions.log` in the same folder.

## Docker on this Mac

- Docker Desktop 4.102 uses **Docker VMM**, which returns memory Linux frees to macOS.
  The VM process is `com.docker.sailor`; with Apple's framework it was
  `com.apple.Virtualization.VirtualMachine`. Both match the `vm` rule in
  `rules/default.toml`.
- Linux keeps its file cache, and that cache still counts as claimed. The
  `docker-release` action ("Give it back") clears it from a throwaway privileged
  `alpine:3` container. Running containers are not affected.
- `~/Library/Group Containers/group.com.docker` is blocked by macOS privacy (TCC). To read
  or change Docker settings, use the backend socket instead:
  `curl --unix-socket ~/Library/Containers/com.docker.docker/Data/backend.sock http://localhost/app/settings`
  (GET returns the settings; POST the whole modified document to save it). Then apply with
  `docker desktop restart`. If the restart hangs, kill the leftover `com.docker.backend`
  processes and run `docker desktop start`.

## Where to continue

`audit/` (git-ignored, local only) holds the RAM audit of this Mac: findings, numbers and
the next steps. Start with the newest file there.
