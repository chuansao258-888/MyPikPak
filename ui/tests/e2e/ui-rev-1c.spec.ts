import { expect, test } from "@playwright/test";

// UI-REV-1C (user 2026-12-06): the sidebar and settings selection plates have no white top highlight.
for (const width of [1440, 980]) {
  test(`ui_rev_1c_selection_plates_have_no_white_top_highlight_at_${width}`, async ({ page }) => {
    await page.setViewportSize({ width, height: 800 });
    await page.goto("/?scenario=m7b&chrome=hidden&delayMs=0");
    await page.getByRole("button", { name: "使用 Google 登录" }).click();
    await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
    const sidebarShadow = await page.locator(".mp-sidebar .mp-nav-indicator").evaluate((node) => getComputedStyle(node).boxShadow);
    expect(sidebarShadow).not.toMatch(/rgba?\(255, 255, 255/);
    // The compact sidebar at 980 hides the account-card settings button; the settings plate is width-independent.
    if (width < 1024) return;
    await page.getByRole("button", { name: "设置" }).first().click();
    const settingsPlate = page.getByRole("dialog", { name: "设置" }).locator(".mp-nav-indicator");
    await expect(settingsPlate).toHaveCount(1);
    const settingsShadow = await settingsPlate.evaluate((node) => getComputedStyle(node).boxShadow);
    expect(settingsShadow).not.toMatch(/rgba?\(255, 255, 255/);
  });
}
