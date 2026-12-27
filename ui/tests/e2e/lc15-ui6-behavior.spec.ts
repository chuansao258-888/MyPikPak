// Round 015 UI pass 6: behaviour rulings with screenshots at 1440x900 and 980x720.
import fs from "node:fs";
import path from "node:path";
import { expect, test, type Page } from "@playwright/test";
import { openM4, trashNav } from "./m4-helpers";

const SHOTS_DIR = path.resolve(import.meta.dirname, "../../../.local/runs/lc15/shots-r6");
test.use({ launchOptions: { ignoreDefaultArgs: ["--hide-scrollbars"] } });
test.beforeAll(() => { fs.mkdirSync(SHOTS_DIR, { recursive: true }); });

async function openScenario(page: Page, width: number, scenario: string, extra = "") {
  await page.setViewportSize({ width, height: width === 980 ? 720 : 900 });
  await page.clock.setFixedTime(new Date("2026-11-22T20:00:00+08:00"));
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto(`/?scenario=${scenario}&chrome=hidden&delayMs=0${extra}`, { timeout: 15_000 });
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
}

for (const width of [1440, 980] as const) {
  test(`LC-43 context menu and submenu stay inside the window at ${width}`, async ({ page }) => {
    test.setTimeout(60_000);
    await openScenario(page, width, "m7a");
    await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
    const options = page.locator(".mp-file-grid [role=option]");
    await expect(options.first()).toBeVisible();
    const count = await options.count();
    const spots = [
      { name: "first", index: 0, withMenuShot: false },
      { name: "middle", index: Math.floor(count / 2), withMenuShot: true },
    ];
    for (const spot of spots) {
      const option = options.nth(spot.index);
      const rect = await option.boundingBox();
      expect(rect, `option box ${spot.name}`).not.toBeNull();
      // The upper part of the card: the lower part may lie under the selection bar that the first right click opened.
      await page.mouse.click(rect!.x + Math.min(40, rect!.width / 2), rect!.y + Math.min(40, rect!.height / 2), { button: "right" });
      const menu = page.getByRole("menu", { name: "条目操作" });
      await expect(menu).toBeVisible();
      const box = await menu.boundingBox();
      const viewport = page.viewportSize()!;
      expect(box, `menu box at ${width}`).not.toBeNull();
      expect(box!.x).toBeGreaterThanOrEqual(8);
      expect(box!.y).toBeGreaterThanOrEqual(8);
      expect(box!.x + box!.width).toBeLessThanOrEqual(viewport.width - 8 + 0.5);
      expect(box!.y + box!.height).toBeLessThanOrEqual(viewport.height - 8 + 0.5);
      // Row text underneath must not ghost through the menu surface.
      expect(await menu.evaluate((node) => getComputedStyle(node).backgroundColor)).toMatch(/^rgb\(/);
      const hits = await menu.evaluate((node) => {
        const entries = Array.from(node.querySelectorAll<HTMLElement>('[role="menuitem"]'));
        return entries.map((entry) => {
          const rect = entry.getBoundingClientRect();
          const cx = Math.min(window.innerWidth - 1, Math.max(0, rect.left + rect.width / 2));
          const cy = Math.min(window.innerHeight - 1, Math.max(0, rect.top + rect.height / 2));
          const top = document.elementFromPoint(cx, cy);
          return { name: entry.textContent?.trim() ?? "", hit: Boolean(top && entry.contains(top)) };
        });
      });
      for (const hit of hits) expect(hit.hit, `entry hit ${hit.name} at ${width}`).toBe(true);
      if (spot.withMenuShot) {
        const addTo = menu.getByRole("menuitem", { name: "加入片单" });
        if (await addTo.count()) {
          await addTo.hover();
          const submenu = page.getByRole("menu", { name: "最近使用的片单" });
          await expect(submenu).toBeVisible();
          const subBox = await submenu.boundingBox();
          expect(subBox!.x).toBeGreaterThanOrEqual(8);
          expect(subBox!.y).toBeGreaterThanOrEqual(8);
          expect(subBox!.x + subBox!.width).toBeLessThanOrEqual(viewport.width - 8 + 0.5);
          expect(subBox!.y + subBox!.height).toBeLessThanOrEqual(viewport.height - 8 + 0.5);
        }
        await page.screenshot({ path: path.join(SHOTS_DIR, `lc43-menu-inside-${width}.png`) });
      }
      await page.keyboard.press("Escape");
      await expect(menu).toHaveCount(0);
      // Right-click selects the card; clear it so the fixed selection bar does not cover the next spot.
      const cancelSelection = page.locator(".mp-selection-header").getByRole("button", { name: "取消选择" });
      if (await cancelSelection.count()) await cancelSelection.click();
    }
    // The last card: scroll the list to its end and right-click the last visible option.
    await page.locator(".mp-content-scroll").evaluate((node) => { node.scrollTop = node.scrollHeight; });
    await page.waitForTimeout(150);
    const last = page.locator(".mp-file-grid [role=option]").last();
    const lastRect = await last.boundingBox();
    expect(lastRect, "last option box").not.toBeNull();
    await page.mouse.click(lastRect!.x + Math.min(40, lastRect!.width / 2), lastRect!.y + lastRect!.height / 2, { button: "right" });
    const lastMenu = page.getByRole("menu", { name: "条目操作" });
    await expect(lastMenu).toBeVisible();
    const lastBox = await lastMenu.boundingBox();
    const lastViewport = page.viewportSize()!;
    expect(lastBox!.x).toBeGreaterThanOrEqual(8);
    expect(lastBox!.y).toBeGreaterThanOrEqual(8);
    expect(lastBox!.x + lastBox!.width).toBeLessThanOrEqual(lastViewport.width - 8 + 0.5);
    expect(lastBox!.y + lastBox!.height).toBeLessThanOrEqual(lastViewport.height - 8 + 0.5);
    await page.keyboard.press("Escape");
  });

  test(`LC-41 every file reaches the viewer and an unsupported format shows its card at ${width}`, async ({ page }) => {
    test.setTimeout(60_000);
    await openScenario(page, width, "m7a", "&mediaPlayback=1");
    const list = page.getByRole("listbox", { name: "文件与文件夹列表" });
    const doc = list.getByRole("option", { name: /拍摄清单\.pdf/ });
    await expect(doc).toBeVisible();
    const entryId = await doc.getAttribute("data-entry-id");
    await page.evaluate(() => { if (window.previewPlaybackOpens) window.previewPlaybackOpens.length = 0; });
    await doc.click();
    await page.keyboard.press("Enter");
    await expect.poll(() => page.evaluate(() => window.previewPlaybackOpens)).toEqual([
      { entryId, expectedSessionId: "fixture-session-1" },
    ]);
    await expect(doc).toBeFocused();
    await page.evaluate(() => { if (window.previewPlaybackOpens) window.previewPlaybackOpens.length = 0; });
    await doc.dblclick();
    await expect.poll(() => page.evaluate(() => window.previewPlaybackOpens)).toEqual([
      { entryId, expectedSessionId: "fixture-session-1" },
    ]);
    await doc.click({ button: "right" });
    await expect(page.getByRole("menuitem", { name: "打开" })).toBeVisible();
    await page.keyboard.press("Escape");

    await page.goto("/?scenario=viewer-preview-unsupported&chrome=hidden&delayMs=0", { timeout: 15_000 });
    await expect(page.getByText("此格式暂不支持预览")).toBeVisible();
    const card = page.locator(".mp-viewer-overlay-card");
    await expect(card.getByText(/设计稿\.psd/)).toBeVisible();
    await expect(card.getByText(/50\.0 MB/)).toBeVisible();
    await expect(card.getByRole("button", { name: /^下载$/ })).toBeVisible();
    await expect(card.getByRole("button", { name: "用默认应用打开" })).toHaveCount(0);
    await page.screenshot({ path: path.join(SHOTS_DIR, `lc41-viewer-unsupported-${width}.png`) });
  });

  test(`LC-42 trash shows 剩余时间 with the remaining time at ${width}`, async ({ page }) => {
    await page.clock.setFixedTime(new Date("2026-11-22T20:00:00+08:00"));
    await page.setViewportSize({ width, height: width === 980 ? 720 : 900 });
    await page.emulateMedia({ reducedMotion: "reduce" });
    await openM4(page);
    await page.setViewportSize({ width, height: width === 980 ? 720 : 900 });
    await trashNav(page).click();
    const row = page.getByRole("option").first();
    await expect(row).toBeVisible();
    await expect(page.locator(".mp-list-header")).toContainText("剩余时间");
    await expect(page.locator(".mp-list-header")).not.toContainText("删除时间");
    const cell = row.locator(".mp-file-row-cell").nth(1);
    await expect(cell).toHaveText(/^(\d+ 天|\d+ 小时|即将删除)$/);
    await expect(cell).toHaveAttribute("title", /^将于 \d{4}\/\d{2}\/\d{2} 彻底删除$/);
    await page.screenshot({ path: path.join(SHOTS_DIR, `lc42-trash-remaining-${width}.png`) });
  });
}

test("UI-29 the toolbar never folds a single action at 980 or 800", async ({ page }) => {
  for (const width of [1440, 980, 800]) {
    await openScenario(page, width, "m7b");
    await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
    await expect(page.locator(".mp-toolbar-more")).toHaveCount(0);
    await expect(page.getByRole("button", { name: "云下载", exact: true })).toBeVisible();
    if (width === 1440 || width === 980) {
      await page.screenshot({ path: path.join(SHOTS_DIR, `ui29-toolbar-${width}.png`) });
    }
  }
});

test("UI-28 the first filter chip sits at one place across pages at 1440 and 980", async ({ page }) => {
  test.setTimeout(90_000);
  for (const width of [1440, 980] as const) {
    const measured: Record<string, { x: number; y: number }> = {};
    const chip = async (label: string) => {
      const box = await page.locator(".mp-filter-chip:visible").first().boundingBox();
      expect(box, `chip box ${label} @ ${width}`).not.toBeNull();
      measured[label] = { x: box!.x, y: box!.y };
      await page.screenshot({ path: path.join(SHOTS_DIR, `ui28-chips-${label}-${width}.png`) });
    };
    await openScenario(page, width, "m7a");
    await expect(page.locator(".mp-filter-chip:visible").first()).toBeVisible();
    await chip("files");
    await page.getByRole("navigation").getByRole("button", { name: "最近添加", exact: true }).click();
    await expect(page.getByRole("heading", { name: "最近添加", exact: true })).toBeVisible();
    await chip("recent");
    await page.getByRole("navigation").getByRole("button", { name: "已加星标", exact: true }).click();
    await expect(page.getByRole("heading", { name: "已加星标", exact: true })).toBeVisible();
    await chip("starred");

    await openScenario(page, width, "m5a-uploads");
    await page.getByRole("navigation").getByRole("button", { name: "传输", exact: true }).click();
    await expect(page.getByRole("heading", { name: "传输", exact: true })).toBeVisible();
    await chip("transfers");

    await openScenario(page, width, "share-lifecycle&shareMode=");
    await page.getByRole("navigation").getByRole("button", { name: "我的分享", exact: true }).click();
    await expect(page.getByRole("table", { name: "分享列表" })).toBeVisible();
    await chip("shares");

    await openScenario(page, width, "history-list");
    await page.getByRole("navigation").getByRole("button", { name: "播放历史", exact: true }).click();
    await expect(page.locator(".mp-history-row").first()).toBeVisible();
    await chip("history");

    const base = measured.files!;
    for (const [label, pos] of Object.entries(measured)) {
      expect(Math.abs(pos.y - base.y), `${label} chip y vs files @ ${width}`).toBeLessThanOrEqual(1.5);
      expect(Math.abs(pos.x - base.x), `${label} chip x vs files @ ${width}`).toBeLessThanOrEqual(1.5);
    }
  }
});

test("UI-36 keyboard: search overlay focus/arrows and one Tab stop per file list", async ({ page }) => {
  test.setTimeout(60_000);
  await openScenario(page, 1440, "m7a");
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
  const list = page.getByRole("listbox", { name: "文件与文件夹列表" });
  const options = list.getByRole("option");
  await expect(options.first()).toBeVisible();
  const tabStops = await list.locator('[role="option"][tabindex="0"]').count();
  expect(tabStops).toBe(1);
  await options.first().focus();
  await page.keyboard.press("ArrowDown");
  await expect(options.nth(1)).toBeFocused();
  await expect(options.nth(1)).toHaveAttribute("tabindex", "0");
  await expect(options.first()).toHaveAttribute("tabindex", "-1");

  const field = page.getByRole("textbox", { name: "搜索云盘文件、文件夹" });
  await field.click();
  const overlay = page.getByRole("dialog", { name: "原位搜索" });
  await expect(overlay).toBeVisible();
  await field.fill("海边");
  await field.press("Enter");
  await field.click();
  await field.fill("夜空");
  await field.press("Enter");
  await field.click();
  await expect(overlay).toBeVisible();
  await page.keyboard.press("ArrowDown");
  await expect(overlay.locator(".mp-search-history-keyword").first()).toBeFocused();
  await page.keyboard.press("ArrowUp");
  await expect(field).toBeFocused();
  await page.keyboard.press("Tab");
  await page.keyboard.press("Tab");
  await expect(overlay).toHaveCount(0);
});

test("UI-18 completed download row menu offers 打开文件夹 and 删除", async ({ page }) => {
  for (const width of [1440, 980] as const) {
    await openScenario(page, width, "ui-active-transfers");
    await page.getByRole("navigation").getByRole("button", { name: "传输", exact: true }).click();
    await expect(page.getByRole("heading", { name: "传输", exact: true })).toBeVisible();
    await page.locator(".mp-filter-chip:visible").filter({ hasText: "已完成" }).first().click();
    const row = page.locator('.mp-task-row[data-state="completed"]').first();
    await expect(row).toBeVisible();
    await expect(row.getByRole("button", { name: /更多/ })).toHaveCount(0);
    await row.click({ button: "right", position: { x: 80, y: 12 } });
    const menu = page.getByRole("menu", { name: "传输操作" });
    await expect(menu.getByRole("menuitem", { name: "打开文件夹" })).toBeVisible();
    await expect(menu.getByRole("menuitem", { name: "删除" })).toBeVisible();
    await page.screenshot({ path: path.join(SHOTS_DIR, `ui18-transfer-row-menu-${width}.png`) });
    await page.keyboard.press("Escape");
  }
});
