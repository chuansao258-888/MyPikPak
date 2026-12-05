import { expect, test } from "@playwright/test";

const VIEWPORTS = [
  { width: 1440, height: 900 },
  { width: 980, height: 700 },
] as const;

for (const vp of VIEWPORTS) {
  test(`THC-O4, R58-C: details renders local fields before delayed DRV-04, updates folder stats, omits empty rows, and location link navigates (${vp.width}x${vp.height})`, async ({ page }) => {
    await page.setViewportSize(vp);
    await page.goto("/?scenario=normal&chrome=hidden&delayMs=400");

    await page.getByRole("button", { name: "使用 Google 登录" }).click();
    await expect(page.getByRole("option", { name: /旅行照片/ })).toBeVisible({ timeout: 5_000 });

    await page.getByRole("option", { name: /旅行照片/ }).click();
    await page.getByRole("button", { name: "详细信息" }).click();

    const dialog = page.locator("dialog[data-dialog='file-detail']");
    await expect(dialog).toBeVisible();
    // Locally known fields appear immediately before the 400ms DRV-04 response.
    await expect(dialog.locator(".mp-detail-name")).toHaveText("旅行照片");
    await expect(dialog.locator(".mp-detail-subtitle")).toHaveText("统计中…");

    // UX-09 folders show an item count without a byte-size summary.
    await expect(dialog.locator(".mp-detail-subtitle")).toHaveText("6 个项目", { timeout: 5_000 });

    // UX-09 keeps type and creation time visible; empty source/link rows are omitted.
    await expect(dialog.getByText("创建时间")).toBeVisible();
    await expect(dialog.getByText("类型")).toBeVisible();
    await expect(dialog.getByText("添加来源")).toHaveCount(0);
    await expect(dialog.getByText("资源链接")).toHaveCount(0);

    // 文件位置 link is visible and navigates.
    await expect(dialog.getByText("文件位置")).toBeVisible();
    await dialog.locator(".mp-detail-link").click();
    await expect(dialog).toBeHidden();
    await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
  });
}
