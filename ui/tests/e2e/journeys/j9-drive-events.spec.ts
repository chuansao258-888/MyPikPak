import { expect, test } from "@playwright/test";

test("BRW-B12: an open folder refreshes locally after a drive event without loading or scroll reset", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 300 });
  await page.goto("/?scenario=drive-events&chrome=hidden&delayMs=0");
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
  const row = page.getByRole("option").first();
  await expect(row).toBeVisible();
  await row.click();
  const scroller = page.getByTestId("content-scroll");
  const scrollTop = await scroller.evaluate((element) => {
    element.scrollTop = 120;
    return element.scrollTop;
  });

  await page.evaluate(() => window.previewDriveChangeTest?.emitForRoot());

  await expect(page.getByText("事件新增文件.txt")).toBeVisible();
  await expect(page.getByRole("heading", { name: "正在读取目录" })).toHaveCount(0);
  await expect.poll(() => scroller.evaluate((element) => element.scrollTop)).toBe(scrollTop);
  await expect(row).toHaveAttribute("aria-selected", "true");
});
