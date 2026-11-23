// Throwaway: capture the restyle demo at three user transparency levels (headless, silent).
import { spawn } from "node:child_process";
import { mkdirSync } from "node:fs";
import { chromium } from "@playwright/test";

const OUT = "C:/Users/guany/Desktop/MyPikPak/.local/ui-restyle-demo/transparency";
const origin = "http://127.0.0.1:5196";
const levels = [["min", 0.45], ["default", 1], ["max", 2]];
mkdirSync(OUT, { recursive: true });
const server = spawn("npm.cmd", ["exec", "--", "vite", "--host", "127.0.0.1", "--port", "5196", "--strictPort"],
  { cwd: "C:/Users/guany/Desktop/MyPikPak-ui/ui", shell: true, windowsHide: true, stdio: "ignore" });
for (let i = 0; i < 120; i++) { try { if ((await fetch(origin)).ok) break; } catch {} await new Promise((r) => setTimeout(r, 500)); }
const browser = await chromium.launch({ headless: true });
try {
  for (const [name, value] of levels) {
    for (const view of ["selection", "dialog"]) {
      const ctx = await browser.newContext({ viewport: { width: 1440, height: 900 }, deviceScaleFactor: 1, reducedMotion: "reduce" });
      const page = await ctx.newPage();
      await page.goto(`${origin}/?scenario=m5a-uploads&chrome=hidden&delayMs=0`);
      await page.addStyleTag({ content: `:root:root { --glass-opacity: ${value}; }` });
      await page.getByRole("button", { name: "发起授权登录" }).click();
      await page.getByRole("option").first().waitFor();
      await page.waitForTimeout(2800); // let the login toast fade out
      if (view === "selection") {
        await page.getByRole("option").nth(0).click();
        await page.getByRole("option").nth(1).click({ modifiers: ["Control"] });
      } else {
        await page.getByRole("button", { name: "上传", exact: true }).click();
        await page.getByRole("menuitem", { name: "上传文件", exact: true }).click();
        await page.getByRole("dialog", { name: "确认上传" }).waitFor();
      }
      await page.waitForTimeout(500);
      await page.screenshot({ path: `${OUT}/${name}-${view}.png` });
      console.log(`ok ${name}-${view}`);
      await ctx.close();
    }
  }
} finally {
  await browser.close();
  spawn("taskkill", ["/pid", String(server.pid), "/T", "/F"], { windowsHide: true, stdio: "ignore" });
}
