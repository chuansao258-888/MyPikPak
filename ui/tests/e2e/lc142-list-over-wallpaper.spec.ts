import { expect, test } from "@playwright/test";
import { applyAppearance, expectReadable, paintCheckerWallpaper } from "./helpers/appearance";
import { openNav, signInAt } from "./helpers/lc15-pages";

// LC-142: at transparency 100 over a wallpaper with both black and white fields,
// every list view keeps >= 4.5:1 contrast and .mp-file-row-name uses weight 500.

const LIST_PAGES = [
  { name: "全部文件", scenario: "m7a", extra: "", prepare: async (page: import("@playwright/test").Page) => {
    await page.getByRole("button", { name: "列表视图" }).click();
    await expect(page.locator(".mp-list-panel .mp-file-row-name").first()).toBeVisible();
  }, selectors: [".mp-list-panel .mp-file-row-name", ".mp-list-panel .mp-file-row-cell"], checkWeight: true },
  { name: "回收站", scenario: "m4-writes", extra: "", prepare: async (page: import("@playwright/test").Page) => {
    await openNav(page, "回收站");
    await expect(page.locator(".mp-list-panel .mp-file-row-name").first()).toBeVisible();
  }, selectors: [".mp-list-panel .mp-file-row-name"], checkWeight: true },
  { name: "播放历史", scenario: "history-list", extra: "", prepare: async (page: import("@playwright/test").Page) => {
    await openNav(page, "播放历史");
    await expect(page.locator(".mp-history-list-panel .mp-history-row").first()).toBeVisible();
  }, selectors: [".mp-history-list-panel .mp-history-group-title", ".mp-history-list-panel .mp-history-row-name"], checkWeight: false },
  { name: "我的分享", scenario: "share-lifecycle", extra: "&shareMode=", prepare: async (page: import("@playwright/test").Page) => {
    await openNav(page, "我的分享");
    await expect(page.locator(".mp-share-table-wrap .mp-file-row-name").first()).toBeVisible();
  }, selectors: [".mp-share-table-wrap .mp-file-row-name"], checkWeight: true },
] as const;

for (const width of [1440, 980]) {
  for (const mean of ["dark", "light"] as const) {
    test(`lc142 list views stay readable on ${mean}-mean black/white wallpaper at ${width}`, async ({ page }) => {
      test.setTimeout(120_000);
      for (const spec of LIST_PAGES) {
        await signInAt(page, width, spec.scenario, spec.extra);
        await spec.prepare(page);
        const wall = await paintCheckerWallpaper(page, mean);
        await applyAppearance(page, wall, 100, 100);
        await expect(page.locator("html")).toHaveAttribute("data-card-ink", mean === "dark" ? "light" : "dark");
        await expectReadable(page, [...spec.selectors], `LC-142 ${spec.name} ${mean} ${width}`);
        if (spec.checkWeight) {
          const weight = await page.locator(".mp-file-row-name").first().evaluate((el) => getComputedStyle(el).fontWeight);
          expect(weight, `LC-142 ${spec.name} font-weight`).toBe("500");
        }
      }
    });
  }
}
