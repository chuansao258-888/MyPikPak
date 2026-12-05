import { expect, test } from "@playwright/test";

test("preview viewer.html entry renders ViewerPage directly without login shell", async ({ page }) => {
  await page.setViewportSize({ width: 1320, height: 860 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("/viewer.html?scenario=viewer-image-ok");

  await expect(page.getByText("4032 × 3024")).toBeVisible();
  await expect(page.getByText("3 / 16")).toBeVisible();
  await expect(page.getByRole("button", { name: "使用 Google 登录" })).toHaveCount(0);
});

test("history 打开/继续播放 calls playback_open port, and mediaResolve=0 hides sidebar entry and preview", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("/?scenario=history-list&chrome=hidden&delayMs=0");
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();

  await page.getByRole("button", { name: "播放历史" }).click();
  // HIST-UX: every row also has 「打开所在文件夹 …」, so match the image row's own 「打开」 exactly.
  const imageRow = page.locator('[data-entry-id="hist-3"]');
  await imageRow.hover();
  await expect(imageRow.getByRole("button", { name: "打开", exact: true })).toBeVisible();
  await imageRow.getByRole("button", { name: "打开", exact: true }).click();

  const opens = await page.evaluate(() => window.previewPlaybackOpens);
  expect(opens).toEqual([{ entryId: "hist-3", expectedSessionId: "fixture-session-1" }]);

  // Capability off: sidebar entry 播放历史 is hidden
  await page.goto("/?scenario=history-list&chrome=hidden&delayMs=0&mediaResolve=0");
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
  await expect(page.getByRole("button", { name: "播放历史" })).toHaveCount(0);
});
