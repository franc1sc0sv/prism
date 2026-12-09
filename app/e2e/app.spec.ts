// The whole app, end to end: the real UI, a real daemon, real processes.
// Every workload is a copy of the `spin` example started like a terminal command;
// the global teardown fails the run if any of them is still running afterwards.

import { expect, test, type Page } from "@playwright/test";
import { alive, env, gone, kill, open, readPid, rpc, run, sh, startDaemon } from "./helpers";

const SCREENS = [
  ["Overview", "Overview"],
  ["Processes", "Processes"],
  ["Services", "Services"],
  ["Ports", "Ports"],
  ["AI agents", "AI agents"],
  ["Sessions", "Sessions"],
  ["History", "History"],
] as const;

/** Page errors and console errors fail the test that caused them. */
function watchErrors(page: Page): string[] {
  const errors: string[] = [];
  page.on("pageerror", (e) => errors.push(String(e)));
  page.on("console", (m) => m.type() === "error" && errors.push(m.text()));
  return errors;
}

test.describe.configure({ mode: "serial" });

test("every screen opens from the sidebar, with live data and no errors", async ({ page }) => {
  const errors = watchErrors(page);
  await open(page);
  for (const [label, title] of SCREENS) {
    await page.getByRole("button", { name: label, exact: true }).click();
    await expect(page.locator(".title").first()).toHaveText(title);
    await expect(page.getByText("Can't reach Prism's background service")).toHaveCount(0);
    await expect(page).toHaveURL(new RegExp(`#${title === "AI agents" ? "agents" : title.toLowerCase()}`));
  }
  expect(errors).toEqual([]);
});

test("the sidebar holds the window buttons and its tooltips sit beside their icons", async ({ page }) => {
  await open(page);
  const rail = await page.locator(".rail").boundingBox();
  // The macOS window buttons sit at x 20–72, y 22–34 (tauri.conf.json); the floating rail holds them.
  expect(rail!.x).toBeLessThanOrEqual(12);
  expect(rail!.x + rail!.width).toBeGreaterThanOrEqual(80);
  expect(rail!.y).toBeLessThanOrEqual(16);
  const first = await page.locator(".nav").first().boundingBox();
  expect(first!.y).toBeGreaterThan(40); // the first icon starts below the buttons
  const title = await page.locator(".title").first().boundingBox();
  expect(title!.x).toBeGreaterThan(rail!.x + rail!.width);

  const nav = page.getByRole("button", { name: "Services", exact: true });
  await nav.hover();
  const tip = nav.locator(".tip");
  await expect(tip).toHaveCSS("opacity", "1");
  const [n, t] = [await nav.boundingBox(), await tip.boundingBox()];
  expect(t!.x).toBeGreaterThan(n!.x + n!.width); // beside the icon, not over it
  expect(Math.abs(t!.y + t!.height / 2 - (n!.y + n!.height / 2))).toBeLessThan(2); // centred on it
});

test("the overview shows this Mac in cores and gigabytes", async ({ page }) => {
  const { cores } = env();
  await open(page);
  await expect(page.getByText(`${cores} cores`).first()).toBeVisible();
  const snap = await rpc<{ memory: { total: number } }>("snapshot");
  await expect(page.getByText(`of ${Math.round(snap.memory.total / 2 ** 30)} GB`)).toBeVisible();
  await expect(page.getByText("Where your memory goes")).toBeVisible();
  await expect(page.getByText("Needs attention")).toHaveCount(0);
});

test("processes: find a program and stop every copy, with a preview first", async ({ page }) => {
  const a = await run("e2e-spin", ["--secs", "120"]);
  const b = await run("e2e-spin", ["--secs", "120"]);
  const pids = [...a, ...b];
  try {
    await open(page, "processes");
    await page.getByPlaceholder("Search apps, projects, processes").fill("e2e-spin");
    const row = page.locator(".tr", { hasText: "e2e-spin" }).first();
    await expect(row).toBeVisible();
    await row.hover();
    await row.getByRole("button", { name: "Stop all" }).click();

    // The preview lists exactly what will be stopped; nothing has happened yet.
    const sheet = page.locator(".sheet");
    await expect(sheet.locator("h3")).toHaveText("Stop all of e2e-spin");
    await expect(sheet.locator(".items > div")).toHaveCount(2);
    expect(pids.every(alive)).toBe(true);

    await sheet.getByRole("button", { name: "Confirm" }).click();
    await expect(sheet).toContainText("Done: 2 of 2 succeeded.");
    expect(await gone(pids)).toBe(true);
    await sheet.getByRole("button", { name: "Done" }).click();
    await expect(page.getByText("Nothing matches")).toBeVisible();
  } finally {
    kill(pids);
  }
});

test("processes: cancelling a stop leaves the program running", async ({ page }) => {
  const pids = await run("e2e-spin", ["--secs", "60"]);
  try {
    await open(page, "processes", "e2e-spin");
    const row = page.locator(".tr", { hasText: "e2e-spin" }).first();
    await row.hover();
    await row.getByRole("button", { name: /^Stop/ }).first().click();
    await page.locator(".sheet").getByRole("button", { name: "Cancel" }).click();
    await expect(page.locator(".sheet")).toHaveCount(0);
    await page.waitForTimeout(1000);
    expect(alive(pids[0])).toBe(true);
  } finally {
    kill(pids);
  }
});

test("ports: who listens, how far it reaches, and stopping it stops what it started", async ({ page }) => {
  const local = await run("e2e-spin", ["--secs", "120", "--listen", "127.0.0.1:47011", "--children", "2"], 3);
  const open_ = await run("e2e-spin", ["--secs", "120", "--listen", "0.0.0.0:47012"]);
  try {
    await open(page, "ports");
    await page.getByPlaceholder("Port, app, project, container").fill("4701");
    // Ports are re-read every 10 s.
    const localRow = page.locator(".tr", { hasText: ":47011" });
    const openRow = page.locator(".tr", { hasText: ":47012" });
    await expect(localRow).toBeVisible({ timeout: 25_000 });
    await expect(openRow).toBeVisible();
    await expect(localRow).toContainText("e2e-spin");
    await expect(localRow).toContainText(`pid ${local[0]}`);
    await expect(localRow).toContainText("This Mac");
    await expect(openRow).toContainText("Network");

    await page.getByRole("button", { name: "Open to network" }).click();
    await expect(openRow).toBeVisible();
    await expect(localRow).toHaveCount(0);
    await page.getByRole("button", { name: "This Mac only" }).click();
    await expect(localRow).toBeVisible();
    await expect(openRow).toHaveCount(0);

    await localRow.hover();
    await localRow.getByRole("button", { name: "Stop" }).click();
    const sheet = page.locator(".sheet");
    await expect(sheet.locator(".items")).toContainText("and 2 processes it started");
    await sheet.getByRole("button", { name: "Confirm" }).click();
    await expect(sheet).toContainText("Done: 1 of 1 succeeded.");
    expect(await gone(local)).toBe(true); // the listener and both children
    expect(alive(open_[0])).toBe(true); // and nothing else
  } finally {
    kill([...local, ...open_]);
  }
});

test("sessions: a finished command is recorded with what it cost", async ({ page }) => {
  const [pid] = await run("e2e-spin", ["--threads", "2", "--secs", "4", "--mem", "64"]);
  expect(await gone([pid], 15_000)).toBe(true);
  await open(page, "sessions");
  await page.getByRole("button", { name: "Commands", exact: true }).click();
  await page.getByPlaceholder("Command, app, project").fill("e2e-spin");
  const row = page.locator(".tr", { hasText: "e2e-spin" }).first();
  await expect(row).toBeVisible({ timeout: 15_000 });
  await row.click();

  const detail = page.locator(".detail");
  await expect(detail.locator(".d-head")).toContainText(`pid ${pid}`);
  const cpu = await detail.locator(".facts > div").first().locator("b").innerText();
  const coreSec = Number(cpu.replace(/ core-sec$/, ""));
  expect(coreSec).toBeGreaterThanOrEqual(5); // two threads for 4 s ≈ 8 core-seconds
  expect(coreSec).toBeLessThanOrEqual(11);
  await expect(detail.locator(".facts")).toContainText("peak memory");
  // Its timeline is drawn, with the whole Mac alongside it.
  await expect(detail.locator(".timeline svg path").first()).toBeVisible();
  await expect(detail.locator(".legend")).toContainText("whole Mac");
  await detail.getByRole("button", { name: "Memory" }).click();
  await expect(detail.locator(".pane-s").first()).toHaveText("Its memory");
});

test("sessions: a busy Mac is explained, naming the work that saturated it", async ({ page }) => {
  test.setTimeout(120_000);
  const { cores } = env();
  const hog = await run("e2e-hog", ["--threads", String(cores + 2), "--secs", "16"]);
  await new Promise((r) => setTimeout(r, 1500));
  const victim = await run("e2e-spin", ["--threads", "1", "--secs", "12"]);
  try {
    expect(await gone([...victim, ...hog], 40_000)).toBe(true);
    await open(page, "sessions");
    await page.getByRole("button", { name: "Issues", exact: true }).click();

    const v = page.locator(".tr", { hasText: "e2e-spin" }).first();
    await expect(v).toContainText("Slowed by a busy Mac", { timeout: 15_000 });
    await v.click();
    const note = page.locator(".detail .note", { hasText: "saturated" });
    await expect(note).toContainText("e2e-hog");
    await expect(page.locator(".detail .mini").first()).toContainText("e2e-hog");

    const h = page.locator(".tr", { hasText: "e2e-hog" }).first();
    await expect(h).toContainText("Saturating the Mac");
    await h.click();
    await expect(page.locator(".detail .note").first()).toContainText("It kept the Mac's CPU saturated");
    await expect(page.locator(".strip")).toContainText("saturating the Mac");
  } finally {
    kill([...victim, ...hog]);
  }
});

test("AI sessions: an agent is shown live, then recorded with the commands it ran", async ({ page }) => {
  test.setTimeout(120_000);
  const [agent] = await run("claude", ["--secs", "14", "--sh", `${sh("e2e-spin", ["--threads", "2", "--secs", "3"])}; true`]);
  try {
    await open(page, "agents");
    await expect(page.getByText("Claude Code").first()).toBeVisible();
    await expect(page.getByText("No AI agent sessions running")).toHaveCount(0);

    expect(await gone([agent], 30_000)).toBe(true);
    await open(page, "sessions");
    await page.getByRole("button", { name: "AI", exact: true }).click();
    // Real agent sessions on this Mac are listed first, as running; the test's has finished.
    const row = page.locator(".tr", { hasText: "Claude Code", hasNot: page.locator(".dot.live") }).first();
    await expect(row).toBeVisible({ timeout: 15_000 });
    await row.click();
    await expect(page.locator(".detail .d-head")).toContainText(`pid ${agent}`);
    const ran = page.locator(".detail .mini.click", { hasText: "e2e-spin" });
    await expect(ran).toBeVisible();
    // Opening a command it ran shows that command, inside the AI session.
    await ran.click();
    await expect(page.locator(".detail .d-head")).toContainText("e2e-spin");
  } finally {
    kill([agent]);
  }
});

test("history: the chart fills in and switches between measures", async ({ page }) => {
  await open(page, "history");
  await expect(page.locator(".chart svg path").first()).toBeVisible({ timeout: 20_000 });
  // The measure switch (CPU, memory…); the range switch needs days of data.
  const measures = await page.locator(".seg").nth(1).locator("button").all();
  expect(measures.length).toBeGreaterThan(1);
  for (const seg of measures) {
    await seg.click();
    await expect(page.locator(".chart svg path").first()).toBeVisible();
  }
});

test("report: shows where resources went, per group and per command", async ({ page }) => {
  test.setTimeout(90_000);
  const spin = await run("e2e-spin", ["--secs", "6", "--mem", "300"]);
  try {
    expect(await gone(spin, 30_000)).toBe(true);
    await open(page, "report");
    await expect(page.locator(".strip")).toContainText("cores on average", { timeout: 20_000 });
    await expect(page.locator(".tbl .tr").first()).toBeVisible();
    await page.getByRole("button", { name: "Commands", exact: true }).click();
    await expect(page.locator(".tbl .tr", { hasText: "e2e-spin" }).first()).toBeVisible({ timeout: 20_000 });
    const report = await rpc<{ usage: { points: number }; costs: { label: string }[] }>("report");
    expect(report.usage.points).toBeGreaterThan(0);
    expect(report.costs.some((c) => c.label.includes("e2e-spin"))).toBe(true);
  } finally {
    kill(spin);
  }
});

test("services: shows what runs, or says plainly that nothing does", async ({ page }) => {
  await open(page, "services");
  const snap = await rpc<{ services: unknown[] }>("snapshot");
  if (snap.services.length === 0) await expect(page.getByText("No services running")).toBeVisible();
  else await expect(page.locator(".tr").first()).toBeVisible();
  // Only what is running: stopped containers use nothing and are not listed.
  await expect(page.locator(".main").getByText(/stopped/i)).toHaveCount(0);
});

test("processes: sort by any column, and work using nothing reads idle", async ({ page }) => {
  const hog = await run("e2e-hog", ["--threads", "2", "--secs", "45"]);
  const calm = await run("e2e-spin", ["--secs", "45", "--mem", "300"]);
  try {
    await open(page, "processes", "e2e");
    const groups = page.locator(".tr:not(.child)");
    const hogRow = groups.filter({ hasText: "e2e-hog" }).first();
    const calmRow = groups.filter({ hasText: "e2e-spin" }).first();
    await expect(hogRow).toBeVisible();
    await expect(calmRow).toContainText("idle", { timeout: 15_000 });
    const order = async () =>
      (await groups.allInnerTexts()).map((t) => (t.includes("e2e-hog") ? "hog" : t.includes("e2e-spin") ? "calm" : "")).filter(Boolean);

    const cpu = page.getByRole("button", { name: "CPU", exact: true });
    await cpu.click();
    await expect(cpu).toHaveAttribute("aria-sort", "descending");
    await expect.poll(order).toEqual(["hog", "calm"]);
    await cpu.click(); // the same column again flips the order
    await expect(cpu).toHaveAttribute("aria-sort", "ascending");
    await expect.poll(order).toEqual(["calm", "hog"]);

    const memory = page.getByRole("button", { name: "Memory", exact: true });
    await memory.click();
    await expect(memory).toHaveAttribute("aria-sort", "descending");
    await expect(cpu).toHaveAttribute("aria-sort", "none");
    await expect.poll(order).toEqual(["calm", "hog"]); // 300 MB against a few
  } finally {
    kill([...hog, ...calm]);
  }
  expect(await gone([...hog, ...calm], 10_000)).toBe(true);
});

test("every table sorts from its column headers", async ({ page }) => {
  for (const screen of ["processes", "services", "ports", "agents", "sessions"]) {
    await open(page, screen);
    const heads = page.locator(".th .sh");
    if ((await heads.count()) === 0) continue; // an empty screen has no table
    for (const head of await heads.all()) {
      const before = await head.getAttribute("aria-sort");
      await head.click();
      const after = await head.getAttribute("aria-sort");
      expect(after, `${screen}: ${await head.innerText()}`).not.toBe("none");
      if (before !== "none") expect(after).not.toBe(before);
    }
  }
});

test("losing the background service is shown, and the app recovers when it is back", async ({ page }) => {
  const e = env();
  await open(page, "overview");
  await expect(page.locator(".offline")).toHaveCount(0);
  const before = readPid(e);
  process.kill(before, "SIGTERM");
  expect(await gone([before])).toBe(true);
  await expect(page.locator(".offline")).toContainText("isn't answering");
  // The data stays on screen while it is away.
  await expect(page.locator(".title").first()).toHaveText("Overview");

  startDaemon(e);
  await expect(page.locator(".offline")).toHaveCount(0, { timeout: 20_000 });
});

test("the bridge only answers calls that carry its token", async () => {
  const { port } = env();
  const res = await fetch(`http://127.0.0.1:${port}/rpc`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ method: "act", params: { action: "kill", pid: 1, confirm: true } }),
  });
  expect(res.status).toBe(403);
});
