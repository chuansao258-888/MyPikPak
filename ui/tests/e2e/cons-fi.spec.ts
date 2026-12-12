import { expect, test, type Page } from "@playwright/test";

const VIEWPORTS: [number, number][] = [[1440, 900], [980, 720]];

async function signIn(page: Page, w: number, h: number, scenario = "m4-writes") {
  await page.setViewportSize({ width: w, height: h });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto(`/?scenario=${scenario}&chrome=hidden&delayMs=0`);
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("option").first()).toBeVisible();
}

const navTo = (page: Page, name: string) => page.getByRole("navigation").getByRole("button", { name, exact: true });

for (const [w, h] of VIEWPORTS) {
  test.describe(`cons-fi @ ${w}x${h}`, () => {
    // CON-A-1 (CONS-R6): the right-click 移到回收站 uses the same immediate + undo contract as the bar.
    test("CON-A-1 menu 移到回收站 runs immediately, no confirm dialog, offers 撤销", async ({ page }) => {
      await signIn(page, w, h);
      const row = page.getByRole("option", { name: /旅行照片/ }).first();
      await row.click({ button: "right" });
      await page.getByRole("menuitem", { name: "移到回收站" }).click();
      await expect(page.getByRole("dialog")).toHaveCount(0);
      await expect(page.getByRole("button", { name: "撤销", exact: true })).toBeVisible();
    });

    // CONS-R5 (files): Ctrl+A selects the loaded scope; Delete removes to trash with undo (no dialog).
    test("CONS-R5 files Ctrl+A selects all and Delete issues one trash move", async ({ page }) => {
      await signIn(page, w, h);
      // Ctrl+A mirrors the 全选 button: a multi-selection summary appears.
      await page.getByRole("option").first().click();
      await page.getByRole("listbox").focus();
      await page.keyboard.press("Control+a");
      await expect(page.getByText(/已选 [1-9]\d* 项/)).toBeVisible();
      // Delete on a focused row runs the same contract as the bar: immediate, no confirm dialog, undo capsule.
      const target = page.getByRole("option", { name: /旅行照片/ }).first();
      await target.click();
      await target.press("Delete");
      await expect(page.getByRole("dialog")).toHaveCount(0);
      await expect(page.getByRole("button", { name: "撤销", exact: true })).toBeVisible();
      await expect(page.getByRole("option", { name: /旅行照片/ })).toHaveCount(0);
    });

    // CONS-R5 (pins): Delete = 取消固定, the same as the bottom bar.
    test("CONS-R5 pins Delete unpins the selection", async ({ page }) => {
      await signIn(page, w, h);
      const row = page.getByRole("option", { name: /旅行照片/ }).first();
      await row.click({ button: "right" });
      await page.getByRole("menuitem", { name: "固定" }).click();
      await navTo(page, "已固定").click();
      // Scope to the 已固定 page: during the page switch the outgoing files card with the same name is still visible.
      const pinned = page.getByRole("region", { name: "已固定" }).locator("[role='option']", { hasText: "旅行照片" });
      await expect(pinned.first()).toBeVisible();
      const count = await pinned.count();
      await pinned.first().click();
      await pinned.first().press("Delete");
      await expect(page.getByRole("region", { name: "已固定" }).locator("[role='option']", { hasText: "旅行照片" })).toHaveCount(count - 1);
    });

    // CON-P-6 (CONS-R11): the pinned page shows known metadata and never 「未知」.
    test("CON-P-6 pinned page shows known size/date, never 未知", async ({ page }) => {
      await signIn(page, w, h);
      const row = page.getByRole("option", { name: /旅行照片/ }).first();
      await row.click({ button: "right" });
      await page.getByRole("menuitem", { name: "固定" }).click();
      await navTo(page, "已固定").click();
      await expect(page.getByRole("option", { name: /旅行照片/ }).first()).toBeVisible();
      await expect(page.getByText("未知", { exact: true })).toHaveCount(0);
    });

    // CON-R-3 (CONS-R5): after scrolling a large list away and back, focus is restored to the anchor row.
    test("CON-R-3 large list keeps focus on the anchor row after scroll away and back", async ({ page }) => {
      await signIn(page, w, h, "large-folder");
      const first = page.getByRole("option").first();
      await first.click(); // single-select + focus the anchor row
      const anchorId = await first.getAttribute("data-entry-id");
      expect(anchorId).toBeTruthy();
      // scroll far away so the anchor row is recycled, then back so it remounts.
      await page.evaluate(() => { const sc = document.querySelector<HTMLElement>(".mp-content-scroll"); if (sc) sc.scrollTop = sc.scrollHeight; });
      await page.waitForTimeout(120);
      await page.evaluate(() => { const sc = document.querySelector<HTMLElement>(".mp-content-scroll"); if (sc) sc.scrollTop = 0; });
      await page.waitForTimeout(120);
      // DOM focus returns to the anchor row, and a range extension from it selects one more row.
      const focusedId = await page.evaluate(() => document.activeElement?.getAttribute("data-entry-id"));
      expect(focusedId).toBe(anchorId);
      await page.keyboard.press("Shift+ArrowDown");
      await expect(page.getByText("已选 2 项")).toBeVisible();
    });

    // CONS-R9: trash refresh uses the 28px (sm) icon button.
    test("CONS-R9 trash refresh control is the sm icon button", async ({ page }) => {
      await signIn(page, w, h);
      await navTo(page, "回收站").click();
      const refresh = page.getByRole("button", { name: "刷新", exact: true });
      await expect(refresh).toBeVisible();
      const box = await refresh.boundingBox();
      expect(box!.height).toBeLessThanOrEqual(30);
    });
  });
}

// CONS-R10 (viewport-independent content): first-load failure shows the shared region + 重试.
test("CONS-R10 first-load failure shows 重试 not 重试加载", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/?scenario=root-fail-once&chrome=hidden&delayMs=0");
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByText("暂时无法读取此目录")).toBeVisible();
  await expect(page.getByRole("button", { name: "重试", exact: true })).toBeVisible();
  await expect(page.getByRole("button", { name: "重试加载" })).toHaveCount(0);
});
