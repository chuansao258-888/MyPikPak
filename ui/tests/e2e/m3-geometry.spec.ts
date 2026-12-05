import { expect, test } from "@playwright/test";

for (const width of [1440, 980]) {
  test(`transfer row and status column at ${width}px`, async ({ page }) => {
    await page.setViewportSize({ width, height: 900 });
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/?scenario=transfer-mixed&chrome=hidden&delayMs=0");
    await page.getByRole("button", { name: "使用 Google 登录" }).click();
    await page.getByRole("button", { name: "传输", exact: true }).click();
    const chip = page.getByRole("button", { name: "未完成", exact: true });
    await expect(chip).toHaveCSS("white-space", "nowrap");
    expect(Math.abs((await chip.boundingBox())!.width - 65)).toBeLessThanOrEqual(2);
    const row = page.locator(".mp-task-row").filter({ hasText: "拍摄清单.pdf" });
    const track = row.locator(".mp-progress");
    await expect(track).toBeVisible();
    const rowRect = (await row.boundingBox())!;
    const trackRect = (await track.boundingBox())!;
    expect(Math.abs(rowRect.height - 56)).toBeLessThanOrEqual(2);
    expect(Math.abs(trackRect.width - (width === 1440 ? 200 : 160))).toBeLessThanOrEqual(2);
    expect(Math.abs(trackRect.height - 4)).toBeLessThanOrEqual(2);
    expect(trackRect.x).toBeGreaterThan(rowRect.x + rowRect.width / 2);
    await expect(track.locator(".mp-progress-fill")).toHaveCSS("transition-duration", "0s");
  });
}

test("download and removal dialogs keep native widths", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/?scenario=transfer-mixed&chrome=hidden&delayMs=0");
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await page.getByRole("option", { name: /海边日记.mp4/ }).click();
  await page.getByRole("button", { name: "下载到 PC" }).click();
  const download = page.getByRole("dialog", { name: "下载到 PC" });
  await expect(download).toBeVisible();
  await expect(download).toHaveCSS("transform", "none", { timeout: 5_000 });
  const check = async (element: typeof download, width: number, height?: number) => {
    const rect = (await element.boundingBox())!;
    expect(Math.abs(rect.width - width)).toBeLessThanOrEqual(2);
    if (height !== undefined) expect(Math.abs(rect.height - height)).toBeLessThanOrEqual(2);
  };
  await check(download, 520);
  await check(download.locator(".mp-download-thumb"), 128, 88);
  await check(download.getByRole("button", { name: "关闭" }), 32, 32);
  await page.keyboard.press("Escape");
  await expect(download).toHaveCount(0);
  await page.getByRole("button", { name: "传输", exact: true }).click();
  const row = page.locator(".mp-task-row").filter({ hasText: "拍摄清单.pdf" });
  await row.hover();
  await row.getByRole("button", { name: "更多操作 拍摄清单.pdf" }).click();
  await page.getByRole("menuitem", { name: "删除", exact: true }).click();
  const remove = page.getByRole("dialog", { name: "移除下载记录" });
  await expect(remove).toBeVisible();
  await expect(remove).toHaveCSS("transform", "none", { timeout: 5_000 });
  await check(remove, 620);
});
