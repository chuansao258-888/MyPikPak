import { expect, test } from "@playwright/test";

const VIEWPORTS = [
  { width: 1440, height: 900 },
  { width: 980, height: 700 },
] as const;

for (const vp of VIEWPORTS) {
  test(`BRW-B08, BRW-B09: Starred shows local items with no continuation; Recent pages 100 then 500 (${vp.width}x${vp.height})`, async ({ page }) => {
    await page.setViewportSize(vp);
    await page.goto("/?scenario=m7a&facetPaging=contract&driveTest=1&chrome=hidden&delayMs=0");

    await page.getByRole("button", { name: "使用 Google 登录" }).click();
    await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();

    const nav = page.getByRole("navigation", { name: "主导航" });

    // BRW-B09: Starred returns local items in page 1 with no continuation request.
    await nav.getByRole("button", { name: "已加星标" }).click();
    await expect(page.getByRole("heading", { name: "已加星标", exact: true })).toBeVisible();
    await expect(page.locator("[data-pagination-status]")).toHaveAttribute("data-pagination-status", "exhausted");
    await expect(page.getByRole("option").first()).toBeVisible();

    const starredCalls = await page.evaluate(() =>
      (window.previewDriveTest?.facets ?? []).filter((f) => f.facet === "starred"),
    );
    expect(starredCalls).toHaveLength(1);
    expect(starredCalls[0]!.cursor).toBeNull();

    // BRW-B08: Recent pages 100 then 500 (then remaining 50).
    await nav.getByRole("button", { name: "最近添加" }).click();
    await expect(page.getByRole("heading", { name: "最近添加", exact: true })).toBeVisible();
    await expect(page.locator("[data-pagination-status]")).toHaveAttribute("data-pagination-status", "exhausted");

    const recentCalls = await page.evaluate(() =>
      (window.previewDriveTest?.facets ?? []).filter((f) => f.facet === "recent"),
    );
    expect(recentCalls.map((c) => c.itemCount)).toEqual([100, 500, 50]);
    expect(recentCalls[0]!.cursor).toBeNull();
    expect(recentCalls[1]!.cursor).toBe("100");
  });
}
