import { expect, test } from "@playwright/test";

const VIEWPORTS = [
  { width: 1440, height: 900 },
  { width: 980, height: 700 },
] as const;

for (const vp of VIEWPORTS) {
  for (const appendError of ["network", "decode", "session_changed"] as const) {
    test(`BRW-B06: folder page-2 ${appendError} failure keeps page-1 items and inline retry succeeds (${vp.width}x${vp.height})`, async ({ page }) => {
      await page.setViewportSize(vp);
      await page.goto(`/?scenario=append-fail-once&appendError=${appendError}&chrome=hidden&delayMs=0`);

      await page.getByRole("button", { name: "使用 Google 登录" }).click();
      await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();

      const retryAppend = page.getByRole("button", { name: "重试下一页" });
      await expect(retryAppend).toBeVisible();
      await expect(page.locator("[data-pagination-status]")).toHaveAttribute("data-pagination-status", "append_error");
      // Page-1 items remain visible.
      expect(await page.getByRole("option").count()).toBeGreaterThan(0);

      await retryAppend.click();
      await expect(page.locator("[data-pagination-status]")).toHaveAttribute("data-pagination-status", "exhausted");
      await expect(retryAppend).toHaveCount(0);
    });
  }

  test(`BRW-B06, BRW-B10: page-1 failure shows full-page error and re-clicking active sidebar entry re-requests (${vp.width}x${vp.height})`, async ({ page }) => {
    await page.setViewportSize(vp);
    await page.goto("/?scenario=root-fail-once&chrome=hidden&delayMs=0");

    await page.getByRole("button", { name: "使用 Google 登录" }).click();
    await expect(page.getByText("暂时无法读取此目录")).toBeVisible();

    // BRW-B10: re-clicking the active sidebar entry after an error re-requests page 1.
    // Note: root-fail-once only fails once, so clicking 全部文件 or 重试加载 recovers.
    await page.getByRole("navigation", { name: "主导航" }).getByRole("button", { name: "全部文件" }).click();
    await expect(page.getByRole("option").first()).toBeVisible();
  });

  test(`BRW-B06, BRW-B10: facet page-2 failure keeps items and facet page-1 error recovers on sidebar re-click (${vp.width}x${vp.height})`, async ({ page }) => {
    await page.setViewportSize(vp);
    await page.goto("/?scenario=m7a&facetFail=append&chrome=hidden&delayMs=0");
    await page.getByRole("button", { name: "使用 Google 登录" }).click();
    await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();

    const nav = page.getByRole("navigation", { name: "主导航" });
    await nav.getByRole("button", { name: "最近添加" }).click();
    const retryAppend = page.getByRole("button", { name: "重试下一页" });
    await expect(retryAppend).toBeVisible();
    expect(await page.getByRole("option").count()).toBeGreaterThan(0);

    await retryAppend.click();
    await expect(page.locator("[data-pagination-status]")).toHaveAttribute("data-pagination-status", "exhausted");

    // Facet page-1 failure -> full-page error -> re-click active sidebar entry.
    await page.goto("/?scenario=m7a&facetFail=initial&chrome=hidden&delayMs=0");
    await page.getByRole("button", { name: "使用 Google 登录" }).click();
    await nav.getByRole("button", { name: "最近添加" }).click();
    await expect(page.getByText("暂时无法读取此目录")).toBeVisible();
    await nav.getByRole("button", { name: "最近添加" }).click();
    await expect(page.getByRole("option").first()).toBeVisible();
  });
}
