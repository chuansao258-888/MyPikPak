import path from "node:path";
import { defineConfig } from "@playwright/test";

const port = Number(process.env.MYPIKPAK_PREVIEW_PORT ?? 5173);
const origin = `http://127.0.0.1:${port}`;

export default defineConfig({
  testDir: path.resolve(import.meta.dirname, "tests/e2e"),
  testMatch: "**/*.spec.ts",
  outputDir: path.resolve(import.meta.dirname, "dist/playwright"),
  timeout: 45_000,
  expect: {
    timeout: 8_000,
  },
  fullyParallel: false,
  workers: 1,
  use: {
    baseURL: origin,
    headless: true,
    trace: "retain-on-failure",
  },
  webServer: {
    command: `npm.cmd exec -- vite --host 127.0.0.1 --port ${port} --strictPort`,
    url: origin,
    reuseExistingServer: false,
    timeout: 30_000,
  },
});
