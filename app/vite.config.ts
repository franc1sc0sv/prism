/// <reference types="vitest/config" />
import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

// Tauri serves the built files; the dev server is only for UI work.
export default defineConfig({
  plugins: [react()],
  clearScreen: false,
  server: { port: 1420, strictPort: true, host: "0.0.0.0" },
  build: { target: "safari16", outDir: "dist", sourcemap: false },
  // Unit tests only; the end-to-end suite in e2e/ runs with Playwright.
  test: { include: ["src/**/*.test.ts"] },
});
