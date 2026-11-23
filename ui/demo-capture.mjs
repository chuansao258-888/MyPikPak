// Throwaway headless capture for the restyle demo (not part of the product; delete after review).
// Starts two Vite preview servers (before = main checkout, after = restyle worktree) and screenshots
// the same states in both at 1440x900, DPR 1, reduced motion so nothing is caught mid-animation.
import { spawn } from "node:child_process";
import { mkdirSync } from "node:fs";
import { chromium } from "@playwright/test";

const OUT = "C:/Users/guany/Desktop/MyPikPak/.local/ui-restyle-demo";
const targets = [
  { name: "before", dir: "C:/Users/guany/Desktop/MyPikPak/ui", port: 5197 },
  { name: "after", dir: "C:/Users/guany/Desktop/MyPikPak-ui/ui", port: 5196 },
];

function startVite(dir, port) {
  return spawn("npm.cmd", ["exec", "--", "vite", "--host", "127.0.0.1", "--port", String(port), "--strictPort"],
    { cwd: dir, shell: true, windowsHide: true, stdio: "ignore" });
}

async function waitFor(url) {
  for (let i = 0; i < 120; i++) {
    try { if ((await fetch(url)).ok) return; } catch {}
    await new Promise((r) => setTimeout(r, 500));
  }
  throw new Error(`server not ready: ${url}`);
}

async function signIn(page, origin, scenario) {
  await page.goto(`${origin}/?scenario=${scenario}&chrome=hidden&delayMs=0`);
  await page.getByRole("button", { name: "发起授权登录" }).click();
  await page.getByRole("option").first().waitFor();
  await page.waitForTimeout(400);
}

const shots = [
  ["01-files-grid", async (p, o) => { await signIn(p, o, "share-lifecycle&shareMode="); }],
  ["02-files-list", async (p, o) => {
    await signIn(p, o, "share-lifecycle&shareMode=");
    await p.getByRole("button", { name: "列表视图" }).click();
    await p.waitForTimeout(300);
  }],
  ["03-selection", async (p, o) => {
    await signIn(p, o, "m4-writes");
    const opts = p.getByRole("option");
    await opts.nth(1).click();
    await opts.nth(2).click({ modifiers: ["Control"] });
    await p.waitForTimeout(400);
  }],
  ["03b-selection-single", async (p, o) => {
    await signIn(p, o, "m4-writes");
    await p.getByRole("option").nth(1).click();
    await p.waitForTimeout(400);
  }],
  ["04-share-dialog", async (p, o) => {
    await signIn(p, o, "share-lifecycle&shareMode=");
    await p.getByRole("option", { name: /海边日记/ }).click();
    await p.getByRole("button", { name: "分享", exact: true }).click();
    await p.getByRole("dialog", { name: "分享详情", exact: true }).waitFor();
    await p.waitForTimeout(500);
  }],
  ["05-upload-confirm", async (p, o) => {
    await signIn(p, o, "m5a-uploads");
    await p.getByRole("button", { name: "上传", exact: true }).click();
    await p.getByRole("menuitem", { name: "上传文件", exact: true }).click();
    await p.getByRole("dialog", { name: "确认上传" }).waitFor();
    await p.waitForTimeout(500);
  }],
  ["06-transfers-upload", async (p, o) => {
    await signIn(p, o, "m5a-uploads");
    await p.getByRole("button", { name: "上传", exact: true }).click();
    await p.getByRole("menuitem", { name: "上传文件", exact: true }).click();
    await p.getByRole("dialog", { name: "确认上传" }).getByRole("button", { name: /开始上传/ }).click();
    await p.getByRole("heading", { name: "传输 · 本地上传" }).waitFor();
    await p.waitForTimeout(800);
  }],
];

const servers = targets.map((t) => startVite(t.dir, t.port));
const browser = await chromium.launch({ headless: true });
const failures = [];
try {
  for (const t of targets) {
    const origin = `http://127.0.0.1:${t.port}`;
    await waitFor(origin);
    mkdirSync(`${OUT}/${t.name}`, { recursive: true });
    for (const [name, run] of shots) {
      const ctx = await browser.newContext({ viewport: { width: 1440, height: 900 }, deviceScaleFactor: 1, reducedMotion: "reduce" });
      const page = await ctx.newPage();
      try {
        await run(page, origin);
        await page.screenshot({ path: `${OUT}/${t.name}/${name}.png` });
        console.log(`ok ${t.name}/${name}`);
      } catch (e) {
        failures.push(`${t.name}/${name}: ${e.message.split("\n")[0]}`);
      } finally {
        await ctx.close();
      }
    }
  }
} finally {
  await browser.close();
  for (const s of servers) spawn("taskkill", ["/pid", String(s.pid), "/T", "/F"], { windowsHide: true, stdio: "ignore" });
}
if (failures.length) { console.log("FAILURES\n" + failures.join("\n")); process.exitCode = 1; }
