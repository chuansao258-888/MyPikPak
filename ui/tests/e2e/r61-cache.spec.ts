import { expect, test } from "@playwright/test";

test("shares keeps rows, scroll position and hides controls from role queries when inactive", async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 420 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("/?scenario=share-lifecycle&chrome=hidden&delayMs=0");
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();

  await page.getByRole("navigation").getByRole("button", { name: "我的分享", exact: true }).click();
  const table = page.getByRole("table", { name: "分享列表" });
  await expect(table.getByRole("button", { name: "海边日记.mp4 1 个文件", exact: true })).toBeVisible();

  const scroller = page.getByTestId("content-scroll");
  const scrolledTo = await scroller.evaluate((el) => {
    el.scrollTop = 120;
    el.dispatchEvent(new Event("scroll"));
    return el.scrollTop;
  });
  expect(scrolledTo).toBeGreaterThan(0);

  await page.getByRole("navigation").getByRole("button", { name: "全部文件", exact: true }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
  // Hidden kept-alive controls must not be reachable by role queries.
  await expect(page.getByRole("table", { name: "分享列表" })).toHaveCount(0);
  // CONS-R8: the row/header action verb is 取消分享 now; hidden pages must still expose none.
  await expect(page.getByRole("button", { name: /^取消分享/ })).toHaveCount(0);

  await page.getByRole("navigation").getByRole("button", { name: "我的分享", exact: true }).click();
  await expect(page.getByText("正在读取分享…")).toHaveCount(0);
  await expect(table.getByRole("button", { name: "海边日记.mp4 1 个文件", exact: true })).toBeVisible();
  await expect.poll(() => scroller.evaluate((el) => el.scrollTop)).toBe(scrolledTo);
});

test("history keeps rows, scroll position and hides controls from role queries when inactive", async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 420 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("/?scenario=history-list&chrome=hidden&delayMs=0");
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();

  await page.getByRole("navigation").getByRole("button", { name: "播放历史", exact: true }).click();
  await expect(page.getByRole("heading", { name: "播放历史", exact: true })).toBeVisible();
  await expect(page.getByText("展览记录.mp4")).toBeVisible();

  const scroller = page.getByTestId("content-scroll");
  const scrolledTo = await scroller.evaluate((el) => {
    el.scrollTop = 120;
    el.dispatchEvent(new Event("scroll"));
    return el.scrollTop;
  });
  expect(scrolledTo).toBeGreaterThan(0);

  await page.getByRole("navigation").getByRole("button", { name: "全部文件", exact: true }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
  // Hidden kept-alive controls must not be reachable by role queries.
  await expect(page.getByRole("heading", { name: "播放历史", exact: true })).toHaveCount(0);
  await expect(page.getByRole("button", { name: "清除播放历史", exact: true })).toHaveCount(0);

  await page.getByRole("navigation").getByRole("button", { name: "播放历史", exact: true }).click();
  await expect(page.getByText("展览记录.mp4")).toBeVisible();
  await expect.poll(() => scroller.evaluate((el) => el.scrollTop)).toBe(scrolledTo);
});
