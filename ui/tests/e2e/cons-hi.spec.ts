// CONS lane hi — play history cross-page consistency (DESIGN.md CONS-R3..R5, R7, R8, R10).
// Findings: CON-P-4, CON-P-5, CON-A-3, CON-S-1, CON-S-2, CON-R-4, CONS-R5, CONS-R10.
import { expect, test, type Page } from "@playwright/test";

async function openHistory(page: Page, width: number) {
  await page.setViewportSize({ width, height: width === 980 ? 720 : 900 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("/?scenario=history-list&chrome=hidden&delayMs=0");
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
  await page.getByRole("navigation").getByRole("button", { name: "播放历史", exact: true }).click();
  await expect(page.getByRole("heading", { name: "播放历史", exact: true })).toBeVisible();
  await expect(page.locator(".mp-history-row")).toHaveCount(5);
}

// A pointer position inside the history page that is not a row or an interactive
// element (the same elementFromPoint verification the S-lane audit used).
async function clickBlank(page: Page) {
  const pt = await page.evaluate(() => {
    const region = document.querySelector<HTMLElement>(".mp-content-scroll");
    if (!region) return null;
    const r = region.getBoundingClientRect();
    const interactive = ".mp-file-row, button, a, input, select, [role='listitem'], [role='menu'], [role='menuitem'], .mp-selection-bar, .mp-content-title-row, .mp-history-group-title, .mp-history-list-panel section, [tabindex]:not([tabindex='-1'])";
    for (let y = r.bottom - 6; y > r.top; y -= 6) {
      for (const x of [r.left + 20, (r.left + r.right) / 2, r.right - 20]) {
        if (x > innerWidth || y > innerHeight) continue;
        const el = document.elementFromPoint(x, y);
        if (el && !el.closest(interactive) && region.contains(el)) return { x, y };
      }
    }
    return null;
  });
  expect(pt, "blank point inside the history scroll canvas").not.toBeNull();
  await page.mouse.click(pt!.x, pt!.y);
}

for (const width of [1440, 980]) {
  test.describe(`cons-hi history at ${width}px`, () => {
    test("CON-P-4 confirming the delete removes rows without waiting for a reload", async ({ page }) => {
      await openHistory(page, width);
      const rows = page.locator(".mp-history-row");
      await rows.nth(0).click();
      await rows.nth(1).click({ modifiers: ["Control"] });
      await page.locator(".mp-content-title-row").getByRole("button", { name: "删除记录" }).click();
      const dialog = page.getByRole("dialog", { name: "删除 2 条播放记录？" });
      await expect(dialog).toBeVisible();
      await dialog.getByRole("button", { name: "删除记录" }).click();
      // UX-01: rows and dialog leave together; no spinner/blank page in between.
      await expect(rows).toHaveCount(3);
      await expect(dialog).toHaveCount(0);
      await expect(page.getByText("已删除 2 条记录")).toBeVisible();
      await expect(page.locator(".mp-selection-header")).toHaveCount(0);
    });

    test("CON-P-5 + CON-A-3 one verb 删除记录; clear-all keeps its own dialog", async ({ page }) => {
      await openHistory(page, width);
      const row = page.locator(".mp-history-row").nth(0);
      const name = (await row.locator(".mp-history-row-name").innerText()).trim();
      await row.hover();
      await expect(row.getByRole("button", { name: `删除记录 ${name}` })).toBeVisible();
      await expect(row.getByRole("button", { name: /移除|清除/ })).toHaveCount(0);
      await row.getByRole("button", { name: `删除记录 ${name}` }).click();
      const itemDialog = page.getByRole("dialog", { name: "删除 1 条播放记录？" });
      await expect(itemDialog).toBeVisible();
      await expect(itemDialog.getByText(`将删除「${name}」的播放记录。此操作会同步删除 PikPak 播放历史，不影响云盘文件。`)).toBeVisible();
      await expect(itemDialog.getByRole("button", { name: "删除记录" })).toBeVisible();
      await expect(itemDialog.getByRole("button", { name: "清除播放历史？" })).toHaveCount(0);
      await itemDialog.getByRole("button", { name: "取消" }).click();

      // Page-level clear-all is a different scope: its own title and confirm verb stay.
      await page.locator(".mp-content-title-row").getByRole("button", { name: "清除播放历史" }).click();
      const clearDialog = page.getByRole("dialog", { name: "清除播放历史？" });
      await expect(clearDialog.getByRole("button", { name: "确认清除" })).toBeVisible();
      await clearDialog.getByRole("button", { name: "取消" }).click();
    });

    test("CON-S-1 blank left-click clears the selection", async ({ page }) => {
      await openHistory(page, width);
      const rows = page.locator(".mp-history-row");
      await rows.nth(0).click();
      await rows.nth(1).click({ modifiers: ["Control"] });
      await expect(page.locator(".mp-history-row[aria-selected='true']")).toHaveCount(2);
      await clickBlank(page);
      await expect(page.locator(".mp-history-row[aria-selected='true']")).toHaveCount(0);
      await expect(page.locator(".mp-selection-header")).toHaveCount(0);
    });

    test("CON-S-2 + CON-R-4 row right-click: selection rules and bar-parity menu; Esc restores focus", async ({ page }) => {
      await openHistory(page, width);
      const rows = page.locator(".mp-history-row");
      await rows.nth(0).click();
      await rows.nth(1).click({ modifiers: ["Control"] });
      // CONS-R4: right-click on a selected row keeps the set and opens the bulk menu.
      await rows.nth(0).click({ button: "right" });
      const menu = page.getByRole("menu", { name: "播放历史条目操作" });
      await expect(menu).toBeVisible();
      await expect(page.locator(".mp-history-row[aria-selected='true']")).toHaveCount(2);
      // Menu items = the bar items, same names and order (CONS-R4/CONS-R6).
      const barNames = await page.locator('.mp-selection-bar[data-open="true"] button')
        .evaluateAll((bs) => bs.map((b) => (b.getAttribute("aria-label") ?? b.textContent ?? "").trim()));
      const menuNames = (await menu.locator("[role='menuitem']").allTextContents()).map((t) => t.trim());
      expect(menuNames).toEqual(barNames);
      expect(menuNames).toEqual(["删除记录"]);
      await page.keyboard.press("Escape");
      await expect(menu).toHaveCount(0);
      // CONS-R5: Esc restores focus to the row that opened the menu.
      await expect.poll(() => page.evaluate(
        () => (document.activeElement as HTMLElement | null)?.dataset?.entryId ?? null,
      )).toBe("hist-1");

      // Right-click on an unselected row narrows the selection to it.
      await rows.nth(0).click();
      await rows.nth(1).click({ modifiers: ["Control"] });
      await rows.nth(4).click({ button: "right" });
      await expect(menu).toBeVisible();
      await expect(page.locator(".mp-history-row[aria-selected='true']")).toHaveCount(1);
      // The menu action opens the same confirm as the bar (CONS-R6).
      await menu.getByRole("menuitem", { name: "删除记录" }).click();
      await expect(page.getByRole("dialog", { name: "删除 1 条播放记录？" })).toBeVisible();
    });

    test("CONS-R5 Ctrl+A equals 全选, Delete opens the bar's confirm, Esc clears", async ({ page }) => {
      await openHistory(page, width);
      const rows = page.locator(".mp-history-row");
      // Same id set as the 全选 button (CONS-R1).
      await page.locator(".mp-content-title-row").getByRole("button", { name: "全选" }).click();
      await expect(page.locator(".mp-history-row[aria-selected='true']")).toHaveCount(5);
      await page.locator(".mp-content-title-row").getByRole("button", { name: "取消全选" }).click();
      await expect(page.locator(".mp-history-row[aria-selected='true']")).toHaveCount(0);
      await rows.nth(0).click();
      await page.keyboard.press("Control+a");
      await expect(page.locator(".mp-history-row[aria-selected='true']")).toHaveCount(5);
      // Delete = the bar's 删除记录 action (CONS-R6): the same confirm, opened once.
      await page.keyboard.press("Delete");
      const dialog = page.getByRole("dialog", { name: "删除 5 条播放记录？" });
      await expect(dialog).toHaveCount(1);
      await dialog.getByRole("button", { name: "取消" }).click();
      // Esc clears the selection (CONS-R3).
      await rows.nth(0).click();
      await page.keyboard.press("Escape");
      await expect(page.locator(".mp-history-row[aria-selected='true']")).toHaveCount(0);
    });

    test("CONS-R10 first-load failure shows the shared failure state with 重试", async ({ page }) => {
      await page.setViewportSize({ width, height: width === 980 ? 720 : 900 });
      await page.emulateMedia({ reducedMotion: "reduce" });
      await page.goto("/?scenario=history-error&chrome=hidden&delayMs=0");
      await page.getByRole("button", { name: "使用 Google 登录" }).click();
      await page.getByRole("navigation").getByRole("button", { name: "播放历史", exact: true }).click();
      await expect(page.getByText("播放历史加载失败")).toBeVisible();
      await expect(page.getByText("无法读取播放历史，请重试。")).toBeVisible();
      await page.getByRole("button", { name: "重试" }).click();
      await expect(page.locator(".mp-history-row")).toHaveCount(5);
      await expect(page.getByText("播放历史加载失败")).toHaveCount(0);
    });
  });
}
