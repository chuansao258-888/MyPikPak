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
      top: thumb.borderTopWidth, bottom: thumb.borderBottomWidth,
      corners: [thumb.borderTopLeftRadius, thumb.borderTopRightRadius,
        thumb.borderBottomRightRadius, thumb.borderBottomLeftRadius],
      shadow: thumb.boxShadow, color: thumb.backgroundColor };
  });
  const workspace = await read(".mp-content-scroll");
  const settings = await read(".mp-settings-scroll");
  const nav = await read(".mp-settings-nav");
  for (const style of [workspace, settings, nav]) {
    expect(style.scrollbarWidth).not.toBe("thin");
    expect(style.width).toBe("10px");
    expect(10 - parseFloat(style.left) - parseFloat(style.right)).toBe(6);
    expect(style.shadow).toContain("inset");
    expect(style.shadow).toContain("rgba(255, 255, 255, 0.82)");
    expect(style.color).toBe("rgba(86, 96, 112, 0.74)");
  }
  for (const style of [workspace, settings]) {
    const sides = [[style.left, style.top], [style.right, style.top],
      [style.right, style.bottom], [style.left, style.bottom]];
    style.corners.forEach((radius, index) => {
      const parts = radius.split(/\s+/).map(parseFloat);
      expect(parts[0]! - parseFloat(sides[index]![0]!)).toBe(3);
      expect((parts[1] ?? parts[0]!) - parseFloat(sides[index]![1]!)).toBe(3);
    });
  }
  await page.evaluate(() => document.documentElement.dataset.highContrast = "true");
  const high = await read(".mp-settings-scroll");
  expect(high.color).toBe("rgb(26, 34, 48)");
  expect(high.shadow).toContain("rgb(255, 255, 255)");
  expect((await read(".mp-content-scroll")).color).toBe(high.color);
});
