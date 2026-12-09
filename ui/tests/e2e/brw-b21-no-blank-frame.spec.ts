import { expect, test, type Page } from "@playwright/test";
import path from "node:path";

const SHOT_DIR = path.resolve(import.meta.dirname, "../../dist/playwright/brw-b21");

const nav = (page: Page) => page.getByRole("navigation", { name: "主导航" });

async function signInGrid(page: Page, width: number) {
  await page.setViewportSize({ width, height: width === 980 ? 720 : 900 });
  await page.goto("/?scenario=m7a&chrome=hidden&delayMs=0");
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
}

async function ensureGrid(page: Page) {
  const toggle = page.getByRole("button", { name: "网格视图" });
  if ((await toggle.getAttribute("aria-pressed")) !== "true") await toggle.click();
}

/** Warm every sidebar scope once, so each has rows (and a snapshot) before sampling. */
async function warmPages(page: Page) {
  await ensureGrid(page);
  await expect(page.locator(".mp-file-grid .mp-file-card").first()).toBeVisible();
  for (const name of ["最近添加", "已加星标", "全部文件"]) {
    await nav(page).getByRole("button", { name, exact: true }).click();
    await expect(page.getByRole("heading", { name, exact: true })).toBeVisible();
    await ensureGrid(page);
    await expect(page.locator(".mp-file-grid .mp-file-card").first()).toBeVisible();
  }
}

function startSampler(page: Page) {
  return page.evaluate(() => {
    type Sample = { time: number; rows: number; chips: number };
    const samples: Sample[] = [];
    let raf = 0;
    const frame = () => {
      samples.push({
        time: performance.now(),
        rows: document.querySelectorAll(".mp-file-grid .mp-file-card").length,
        chips: document.querySelectorAll(".mp-filter-chip").length,
      });
      raf = requestAnimationFrame(frame);
    };
    frame();
    const win = window as Window & { __brwB21Samples?: Sample[]; __brwB21Raf?: number };
    win.__brwB21Samples = samples;
    win.__brwB21Raf = raf;
  });
}

function stopSampler(page: Page) {
  return page.evaluate(() => {
    const win = window as Window & { __brwB21Samples?: { time: number; rows: number; chips: number }[]; __brwB21Raf?: number };
    if (win.__brwB21Raf !== undefined) cancelAnimationFrame(win.__brwB21Raf);
    const samples = win.__brwB21Samples ?? [];
    delete win.__brwB21Samples;
    return samples;
  });
}

// BRW-B21: grid view, 8 sidebar switches, one sample per animation frame. Both neighbours
// have rows, so no sampled frame may render an empty body (BRW-B21a) and the grid must not
// re-lay through a zero-row state (BRW-B21b).
for (const width of [1440, 980]) {
  test(`brw_b21a page switches never render an empty frame (${width}px)`, async ({ page }) => {
    await signInGrid(page, width);
    await warmPages(page);

    const switches = ["最近添加", "全部文件", "已加星标", "全部文件", "最近添加", "已加星标", "全部文件", "最近添加"];
    await startSampler(page);
    for (const [index, name] of switches.entries()) {
      await nav(page).getByRole("button", { name, exact: true }).click();
      if (index === 2) {
        // Capture the mid-frame of a real switch (before the settle assertion).
        await page.screenshot({ path: path.join(SHOT_DIR, `switch-midframe-${width}.png`) });
      }
      await expect(page.getByRole("heading", { name, exact: true })).toBeVisible();
      await expect(page.locator(".mp-file-grid .mp-file-card").first()).toBeVisible();
    }
      const samples = await stopSampler(page);
      expect(samples.length, "sampled every animation frame across the switches").toBeGreaterThan(switches.length * 2);
      const emptyFrames = samples.filter((sample) => sample.rows === 0);
      expect(emptyFrames, `frames with zero rendered rows: ${JSON.stringify(emptyFrames.slice(0, 5))}`).toHaveLength(0);
      // A frame must never be body-less either (no grid and no filter chips).
      expect(samples.filter((sample) => sample.rows === 0 && sample.chips === 0)).toHaveLength(0);

      await page.screenshot({ path: path.join(SHOT_DIR, `switched-settled-${width}.png`) });
  });
}
