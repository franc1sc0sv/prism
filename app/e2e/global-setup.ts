// Starts what the tests run against, in a throwaway HOME so the user's own Prism is
// never touched: a real `prism daemon` (sampling every 0.5 s) and `prism bridge`,
// which serves the built UI and relays its calls to that daemon.
// The returned teardown stops both and fails the run if any test process is left.

import { execFileSync, spawn } from "node:child_process";
import { randomBytes } from "node:crypto";
import { copyFileSync, existsSync, mkdirSync, rmSync, writeFileSync } from "node:fs";
import { createConnection } from "node:net";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { ENV_FILE, type E2EEnv, readPid, startDaemon } from "./helpers";

const root = join(dirname(fileURLToPath(import.meta.url)), "../..");

async function until(what: string, ok: () => Promise<boolean>, ms = 10_000) {
  const t = Date.now();
  while (Date.now() - t < ms) {
    if (await ok()) return;
    await new Promise((r) => setTimeout(r, 100));
  }
  throw new Error(`${what} did not come up`);
}

const socketUp = (path: string) =>
  new Promise<boolean>((resolve) => {
    const s = createConnection(path, () => (s.end(), resolve(true)));
    s.on("error", () => resolve(false));
  });

export default async function setup() {
  const prism = join(root, "target/fast/prism");
  const spin = join(root, "target/fast/examples/spin");
  const dist = join(root, "app/dist/index.html");
  for (const f of [prism, spin, dist]) if (!existsSync(f)) throw new Error(`missing ${f}: build the daemon, the spin example and the UI first`);

  // Short path: unix socket paths are limited to 104 bytes.
  const home = `/tmp/pe-${process.pid}`;
  rmSync(home, { recursive: true, force: true });
  mkdirSync(join(home, "bin"), { recursive: true });
  // Copies of the workload under the names the UI should show. A copy named `claude`
  // is an AI agent session to Prism.
  for (const name of ["e2e-spin", "e2e-hog", "claude"]) copyFileSync(spin, join(home, "bin", name));

  const env: E2EEnv = {
    root,
    home,
    prism,
    bin: join(home, "bin"),
    token: randomBytes(16).toString("hex"),
    port: 4790 + (process.pid % 100),
    cores: Number(execFileSync("/usr/sbin/sysctl", ["-n", "hw.logicalcpu"]).toString().trim()),
  };
  writeFileSync(ENV_FILE, JSON.stringify(env));

  startDaemon(env);
  const sock = join(home, "Library/Application Support/Prism/prismd.sock");
  const bridge = spawn(prism, ["bridge", "--port", String(env.port), "--dir", join(root, "app/dist"), "--token", env.token], {
    env: { ...process.env, HOME: home },
    stdio: "ignore",
  });
  try {
    await until("the daemon", () => socketUp(sock));
    await until("the bridge", () =>
      fetch(`http://127.0.0.1:${env.port}/`).then(
        (r) => r.ok,
        () => false,
      ),
    );
  } catch (e) {
    // Leave nothing running when setup fails.
    bridge.kill("SIGKILL");
    try {
      process.kill(readPid(env), "SIGKILL");
    } catch {}
    rmSync(home, { recursive: true, force: true });
    throw e;
  }
  // Two samples, so CPU rates exist before the first test.
  await new Promise((r) => setTimeout(r, 1500));

  return async () => {
    bridge.kill("SIGTERM");
    const daemon = readPid(env);
    if (daemon) {
      try {
        process.kill(daemon, "SIGTERM");
      } catch {}
    }
    // Every test process runs from HOME/bin: anything still running there was left behind.
    let left = "";
    try {
      left = execFileSync("/usr/bin/pgrep", ["-fl", `${home}/bin/`]).toString().trim();
    } catch {}
    if (left) {
      try {
        execFileSync("/usr/bin/pkill", ["-9", "-f", `${home}/bin/`]);
      } catch {}
    }
    await new Promise((r) => setTimeout(r, 300));
    const sockLeft = existsSync(sock);
    rmSync(home, { recursive: true, force: true });
    rmSync(ENV_FILE, { force: true });
    if (left) throw new Error(`test processes were left running:\n${left}`);
    if (sockLeft) throw new Error("the daemon left its socket behind");
  };
}
