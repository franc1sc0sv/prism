// Shared by the global setup and the tests: the test environment, the daemon, and the
// workloads (copies of the `spin` example) the tests start and watch.

import { spawn } from "node:child_process";
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { Page } from "@playwright/test";

export const ENV_FILE = join(tmpdir(), "prism-e2e-env.json");

export interface E2EEnv {
  root: string;
  home: string;
  prism: string;
  bin: string;
  token: string;
  port: number;
  cores: number;
}

export const env = (): E2EEnv => JSON.parse(readFileSync(ENV_FILE, "utf8"));

const pidFile = (e: E2EEnv) => join(e.home, "daemon.pid");
export const readPid = (e: E2EEnv) => (existsSync(pidFile(e)) ? Number(readFileSync(pidFile(e), "utf8")) : 0);

/** A real daemon for the test HOME, sampling every 0.5 s. */
export function startDaemon(e: E2EEnv) {
  const d = spawn(e.prism, ["daemon"], {
    env: { ...process.env, HOME: e.home, PRISM_TICK_MS: "500" },
    stdio: "ignore",
    detached: true,
  });
  d.unref();
  writeFileSync(pidFile(e), String(d.pid));
  return d.pid!;
}

/** Opens the real UI (served by the bridge, talking to the test daemon) on a screen. */
export async function open(page: Page, screen = "overview", query = "") {
  const e = env();
  await page.goto(`http://127.0.0.1:${e.port}/?token=${e.token}#${screen}${query ? `?${query}` : ""}`);
  await page.locator(".title").first().waitFor();
}

/** Calls the daemon directly, through the bridge, to check what the UI shows. */
export async function rpc<T = unknown>(method: string, params: Record<string, unknown> = {}): Promise<T> {
  const e = env();
  const res = await fetch(`http://127.0.0.1:${e.port}/rpc`, {
    method: "POST",
    headers: { "Content-Type": "application/json", "X-Prism-Token": e.token },
    body: JSON.stringify({ method, params }),
  });
  const body = (await res.json()) as { result?: T; error?: string };
  if (body.error) throw new Error(body.error);
  return body.result as T;
}

let n = 0;

/**
 * Starts a workload the way a terminal tab would: a shell (not inside this test run)
 * runs it, so Prism records it as its own command. Returns the pids it reported
 * (itself first, then any children).
 */
export async function run(name: "e2e-spin" | "e2e-hog" | "claude", args: string[], expect = 1): Promise<number[]> {
  const e = env();
  const report = join(e.home, `pids-${process.pid}-${n++}`);
  const cmd = [join(e.bin, name), ...args, "--report", report].map((a) => `'${a.replace(/'/g, `'\\''`)}'`).join(" ");
  // The outer shell exits at once, so the inner one belongs to launchd, like a terminal's.
  // `; true` keeps the inner shell as the parent instead of exec-ing the command.
  spawn("/bin/sh", ["-c", `/bin/sh -c "${cmd.replace(/"/g, '\\"')}; true" >/dev/null 2>&1 &`], { stdio: "ignore" });
  const t = Date.now();
  while (Date.now() - t < 10_000) {
    if (existsSync(report)) {
      const pids = readFileSync(report, "utf8").split("\n").filter(Boolean).map(Number);
      if (pids.length >= expect) return pids;
    }
    await new Promise((r) => setTimeout(r, 25));
  }
  throw new Error(`${name} never reported its pids`);
}

export const alive = (pid: number) => {
  try {
    process.kill(pid, 0);
    return true;
  } catch {
    return false;
  }
};

export async function gone(pids: number[], ms = 8000) {
  const t = Date.now();
  while (Date.now() - t < ms) {
    if (!pids.some(alive)) return true;
    await new Promise((r) => setTimeout(r, 100));
  }
  return false;
}

export function kill(pids: number[]) {
  for (const p of pids) {
    try {
      process.kill(p, "SIGKILL");
    } catch {}
  }
}

/** Shell-quotes a command for `spin --sh`. */
export const sh = (name: string, args: string[]) => [join(env().bin, name), ...args].join(" ");
