import path from "node:path";
import { defineConfig } from "vitest/config";
import react from "@vitejs/plugin-react";

// Unit tests format local dates; pin the zone so CI runners (UTC) and dev machines (UTC+8)
// render the same text. Workers inherit process.env.
process.env.TZ = "Asia/Shanghai";

export default defineConfig({
  plugins: [react()],
  test: {
    environment: "jsdom",
    globals: true,
    setupFiles: [path.resolve(import.meta.dirname, "tests/unit/setup.ts")],
    include: ["tests/unit/**/*.test.{ts,tsx}"],
    // Guards read the whole source tree; next to a Rust compile (commit and release gate) 5 s are not enough.
    testTimeout: 20_000,
  },
});
