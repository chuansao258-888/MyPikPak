import { expect, test } from "@playwright/test";

test("UI-R64 unified dual-tone capsule scrollbars across workspace and settings", async ({ page }) => {
  await page.goto("/?scenario=m7b&chrome=hidden&delayMs=0");
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
  await page.getByRole("button", { name: "设置" }).click();
  await expect(page.locator(".mp-settings-scroll")).toBeVisible();
  const read = (selector: string) => page.locator(selector).evaluate((el) => {
    const scrollbar = getComputedStyle(el, "::-webkit-scrollbar");
    const thumb = getComputedStyle(el, "::-webkit-scrollbar-thumb");
    return { scrollbarWidth: getComputedStyle(el).scrollbarWidth, width: scrollbar.width,
      left: thumb.borderLeftWidth, right: thumb.borderRightWidth,
      radius: thumb.borderRadius, shadow: thumb.boxShadow, color: thumb.backgroundColor };
  });
  const workspace = await read(".mp-content-scroll");
  const settings = await read(".mp-settings-scroll");
  for (const style of [workspace, settings]) {
    expect(style.scrollbarWidth).not.toBe("thin");
    expect(style.width).toBe("10px");
    expect(10 - parseFloat(style.left) - parseFloat(style.right)).toBe(6);
    expect(style.shadow).toContain("inset");
  }
  expect(workspace.radius).toBe(settings.radius);
  await page.evaluate(() => document.documentElement.dataset.highContrast = "true");
  const high = await read(".mp-settings-scroll");
  expect(high.color).toBe("rgb(26, 34, 48)");
  expect(high.shadow).toContain("rgb(255, 255, 255)");
  expect((await read(".mp-content-scroll")).color).toBe(high.color);
});
