import { defineConfig } from "@playwright/test";

// One real daemon is shared by every test, and some tests saturate every core on
// purpose, so the tests run one at a time.
export default defineConfig({
  testDir: ".",
  testMatch: "*.spec.ts",
  fullyParallel: false,
  workers: 1,
  timeout: 90_000,
  expect: { timeout: 20_000 },
  reporter: [["list"]],
  globalSetup: "./global-setup.ts",
  use: {
    // The system Chrome: no browser download needed.
    channel: "chrome",
    headless: true,
    viewport: { width: 1040, height: 660 },
    trace: "retain-on-failure",
  },
});
