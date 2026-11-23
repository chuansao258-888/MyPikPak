// Throwaway: notification placement options A (top), B (bottom, current), D (in place). Headless, silent.
import { spawn } from "node:child_process";
import { mkdirSync } from "node:fs";
import { chromium } from "@playwright/test";

const OUT = "C:/Users/guany/Desktop/MyPikPak/.local/ui-restyle-demo/toast";
const origin = "http://127.0.0.1:5196";
mkdirSync(OUT, { recursive: true });
const server = spawn("npm.cmd", ["exec", "--", "vite", "--host", "127.0.0.1", "--port", "5196", "--strictPort"],
  { cwd: "C:/Users/guany/Desktop/MyPikPak-ui/ui", shell: true, windowsHide: true, stdio: "ignore" });
for (let i = 0; i < 120; i++) { try { if ((await fetch(origin)).ok) break; } catch {} await new Promise((r) => setTimeout(r, 500)); }

const TOP = `.mp-toast, .mp-shell:has(.mp-selection-bar[data-open="true"]) .mp-toast, .mp-batch-result--compact {
  top: 96px !important; bottom: auto !important;
  left: calc((100% + var(--shell-pad) + var(--sidebar-width) + var(--content-gap) - var(--shell-right, 20px)) / 2) !important; }`;
const INLINE_HIDE = `.mp-toast, .mp-batch-result--compact { display: none !important; }`;

async function open(page, scenario) {
  await page.goto(`${origin}/?scenario=${scenario}&chrome=hidden&delayMs=0`);
  await page.getByRole("button", { name: "发起授权登录" }).click();
  await page.getByRole("option").first().waitFor();
  await page.waitForTimeout(2800);
}
async function starTwo(page) {
  const o = page.getByRole("option");
  await o.nth(5).click(); await o.nth(6).click({ modifiers: ["Control"] });
  await page.getByRole("button", { name: "加星标", exact: true }).click();
  await page.waitForTimeout(450);
}
async function upload(page) {
  await page.getByRole("button", { name: "上传", exact: true }).click();
  await page.getByRole("menuitem", { name: "上传文件", exact: true }).click();
  await page.getByRole("dialog", { name: "确认上传" }).getByRole("button", { name: /开始上传/ }).click();
  await page.waitForTimeout(600);
}
// D: mock the in-place markers the plan would add (labelled as a mock on the compare page)
async function mockStars(page) {
  await page.evaluate(() => {
    for (const card of document.querySelectorAll('[role="option"][aria-selected="true"]')) {
      const s = document.createElement("span");
      s.textContent = "★";
      s.style.cssText = "position:absolute;right:22px;top:20px;font-size:16px;color:#C27A00;text-shadow:0 1px 2px rgba(255,255,255,.9)";
      card.appendChild(s);
    }
  });
}
async function mockBadge(page, n) {
  await page.evaluate((n) => {
    const nav = [...document.querySelectorAll(".mp-nav-item")].find((e) => e.textContent.includes("传输"));
    const b = document.createElement("span");
    b.textContent = String(n);
    b.style.cssText = "margin-left:auto;font:500 11px/18px 'Noto Sans SC',sans-serif;background:#0066CC;color:#fff;border-radius:9px;padding:0 6px";
    nav.appendChild(b);
  }, n);
}

const cases = [
  ["A-star-top", "m4-writes", [TOP], starTwo, null],
  ["B-star-bottom", "m4-writes", [], starTwo, null],
  ["D-star-inline", "m4-writes", [INLINE_HIDE], starTwo, mockStars],
  ["A-upload-top", "m5a-uploads", [TOP], upload, null],
  ["B-upload-bottom", "m5a-uploads", [], upload, null],
  ["D-upload-inline", "m5a-uploads", [INLINE_HIDE], upload, (p) => mockBadge(p, 3)],
];
const browser = await chromium.launch({ headless: true });
try {
  for (const [name, scenario, styles, act, mock] of cases) {
    const ctx = await browser.newContext({ viewport: { width: 1440, height: 900 }, deviceScaleFactor: 1, reducedMotion: "reduce" });
    const page = await ctx.newPage();
    try {
      await open(page, scenario);
      for (const css of styles) await page.addStyleTag({ content: css });
      await act(page);
      if (mock) await mock(page);
      await page.screenshot({ path: `${OUT}/${name}.png` });
      console.log(`ok ${name}`);
    } catch (e) { console.log(`FAIL ${name}: ${e.message.split("\n")[0]}`); }
    await ctx.close();
  }
} finally {
  await browser.close();
  spawn("taskkill", ["/pid", String(server.pid), "/T", "/F"], { windowsHide: true, stdio: "ignore" });
}
