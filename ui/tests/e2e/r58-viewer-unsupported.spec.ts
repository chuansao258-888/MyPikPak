import { expect, test } from "@playwright/test";

function srgbToLuminance(r: number, g: number, b: number): number {
  const linear = [r, g, b].map((c) => {
    const s = c / 255;
    return s <= 0.03928 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * linear[0]! + 0.7152 * linear[1]! + 0.0722 * linear[2]!;
}

function parseRgb(color: string): [number, number, number] {
  const m = color.match(/rgba?\((\d+),\s*(\d+),\s*(\d+)/);
  if (!m) throw new Error(`Cannot parse color: ${color}`);
  return [Number(m[1]), Number(m[2]), Number(m[3])];
}

function contrastRatio(fg: string, bg: string): number {
  const l1 = srgbToLuminance(...parseRgb(fg));
  const l2 = srgbToLuminance(...parseRgb(bg));
  return (Math.max(l1, l2) + 0.05) / (Math.min(l1, l2) + 0.05);
}

test("R58-D unsupported format shows the stage card with name, size, download and default-app actions", async ({ page }) => {
  await page.setViewportSize({ width: 1320, height: 860 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("/?scenario=viewer-preview-unsupported&chrome=hidden&delayMs=0");

  await expect(page.getByText("此格式暂不支持预览")).toBeVisible();
  const card = page.locator(".mp-viewer-overlay-card");
  await expect(card.getByText(/设计稿\.psd/)).toBeVisible();
  await expect(card.getByText(/50\.0 MB/)).toBeVisible();
  // The generic transient-failure card must not appear for this code.
  await expect(page.getByText("预览读取失败")).toHaveCount(0);
  await expect(page.getByRole("button", { name: "重新读取图片" })).toHaveCount(0);

  await expect(card.getByRole("button", { name: "下载", exact: true })).toBeVisible();
  await expect(card.getByRole("button", { name: "用默认应用打开" })).toBeVisible();

  // MU-24-style contrast on the reused overlay surface.
  const overlayBg = await card.evaluate((el) => getComputedStyle(el).backgroundColor);
  const overlayTitleFg = await card
    .locator(".mp-viewer-overlay-title")
    .evaluate((el) => getComputedStyle(el).color);
  expect(contrastRatio(overlayTitleFg, overlayBg)).toBeGreaterThanOrEqual(4.5);

  await card.getByRole("button", { name: "下载", exact: true }).click();
  await expect(page.getByText("已转交工作区处理")).toBeVisible();
  await card.getByRole("button", { name: "用默认应用打开" }).click();
  await expect(page.getByText("已转交工作区处理")).toBeVisible();

  await page.screenshot({ path: "dist/screenshots/viewer-preview-unsupported.png" });

  // Stepping to a supported neighbour leaves the unsupported state.
  // R58-E: step via the stage edge 下一张 button (the toolbar ‹ › buttons were removed).
  await page.getByRole("button", { name: "下一张" }).click();
  await expect(page.getByText("此格式暂不支持预览")).toHaveCount(0);
  await expect(page.locator(".mp-viewer-image")).toBeVisible();
  await expect(page.getByText("2 / 2")).toBeVisible();
});