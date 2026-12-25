import { expect, test, type Page } from "@playwright/test";

async function signIn(page: Page, path = "/?scenario=m5b&chrome=hidden&delayMs=0") {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto(path);
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
}

function ball(page: Page) {
  return page.getByRole("button", { name: "云下载，2 个活动任务", exact: true });
}

test("summary tabs, failed jump, full transfers and click opens cloud create", async ({ page }) => {
  await signIn(page);
  const bubble = ball(page);
  await expect(bubble).toBeVisible();
  await expect(bubble.locator(".mp-bubble-badge")).toHaveText("2");
  await bubble.hover();
  const panel = page.getByRole("region", { name: "传输摘要" });
  await expect(panel).toBeVisible();
  // BUB-3-01: cloud is the only queue with active work in this scenario.
  await expect(panel.getByRole("tab", { name: "云端", exact: true })).toHaveAttribute("aria-selected", "true");
  await expect(panel.getByText("2 个进行中", { exact: true })).toBeVisible();
  await expect(panel.getByText("海边纪录片.mkv", { exact: true })).toBeVisible();
  await expect(panel.getByText("资料包.zip", { exact: true })).toBeVisible();

  await panel.getByRole("tab", { name: "云端", exact: true }).focus();
  await page.keyboard.press("ArrowRight");
  await expect(panel.getByRole("tab", { name: "完成", exact: true })).toHaveAttribute("aria-selected", "true");
  await page.keyboard.press("End");
  await expect(panel.getByRole("tab", { name: "完成", exact: true })).toHaveAttribute("aria-selected", "true");
  // BUB-3-02: one aggregated failure strip, no static 已完成 rows.
  await expect(panel.locator(".mp-bubble-completed-row")).toHaveCount(0);
  await panel.getByRole("button", { name: /1 项任务失败/ }).click();

  await expect(page.getByRole("heading", { name: "云任务", exact: true })).toBeVisible();
  await expect(page.getByRole("button", { name: "失败", exact: true })).toHaveAttribute("aria-pressed", "true");
  // UI-63: the failed task is on the second page, which a list without rows loads by itself.
  await expect(page.getByRole("listitem").filter({ hasText: "失效链接.bin" })).toBeVisible();

  await page.getByRole("navigation").getByRole("button", { name: "全部文件", exact: true }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
  await bubble.hover();
  await expect(panel).toBeVisible();
  await panel.getByRole("tab", { name: "云端", exact: true }).click();
  await panel.getByRole("button", { name: "完整传输", exact: true }).click();
  await expect(page.getByRole("heading", { name: "云任务", exact: true })).toBeVisible();
  await expect(page.getByRole("button", { name: "进行中", exact: true })).toHaveAttribute("aria-pressed", "true");

  await page.getByRole("navigation").getByRole("button", { name: "全部文件", exact: true }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
  await bubble.click();
  const dialog = page.getByRole("dialog", { name: "粘贴链接或打开种子" });
  await expect(dialog).toBeVisible();
  await dialog.getByRole("button", { name: "取消", exact: true }).click();
  await expect(dialog).toHaveCount(0);
});

test("full transfers opens the upload queue from the upload tab", async ({ page }) => {
  await signIn(page);
  await ball(page).hover();
  const panel = page.getByRole("region", { name: "传输摘要" });
  await expect(panel).toBeVisible();
  await panel.getByRole("tab", { name: "上传", exact: true }).click();
  await panel.getByRole("button", { name: "完整传输", exact: true }).click();
  await expect(page.getByRole("heading", { name: "传输", exact: true })).toBeVisible();
  await expect(page.getByRole("button", { name: "本地上传", exact: true })).toHaveAttribute("aria-pressed", "true");
});

test("reduced motion removes the panel animation and ball hover transform", async ({ page }) => {
  await signIn(page, "/?scenario=m5b&chrome=hidden&delayMs=0&rm=1");
  await expect(page.locator("html")).toHaveAttribute("data-reduced-motion", "true");
  const bubble = ball(page);
  await bubble.hover();
  const panel = page.getByRole("region", { name: "传输摘要" });
  await expect(panel).toBeVisible();
  await expect(panel).toHaveCSS("animation-name", "none");
  await expect(bubble).toHaveCSS("transition-duration", "0s");
  await expect(bubble).toHaveCSS("transform", "none");
});

/** The ball label counts active tasks, which `bubbleRows` changes. */
function anyBall(page: Page) {
  return page.getByRole("button", { name: /^云下载，\d+ 个活动任务$/ });
}

// BUB-2a: the tabs carry their full list and scroll inside the panel.
test("bubble lists every task and scrolls without moving the page", async ({ page }) => {
  await signIn(page, "/?scenario=m5b&chrome=hidden&delayMs=0&bubbleRows=12");
  await anyBall(page).hover();
  const panel = page.getByRole("region", { name: "传输摘要" });
  const list = panel.locator(".mp-bubble-list");
  await expect(list).toBeVisible();
  await expect(list.locator(".mp-bubble-recent-row")).toHaveCount(14);
  // The container scrolls, the panel does not grow and the page does not move.
  await expect(list).toHaveCSS("overflow-y", "auto");
  await expect(list).toHaveCSS("overscroll-behavior", "contain");
  const scrollable = await list.evaluate((node) => node.scrollHeight > node.clientHeight);
  expect(scrollable).toBe(true);
  const before = await page.evaluate(() => window.scrollY);
  await list.hover();
  await page.mouse.wheel(0, 400);
  await expect.poll(() => list.evaluate((node) => node.scrollTop)).toBeGreaterThan(0);
  expect(await page.evaluate(() => window.scrollY)).toBe(before);
  const box = (await panel.boundingBox())!;
  expect(box.height).toBeCloseTo(266.4, 1);
});

// BUB-3-02/03: a hover-revealed row remove opens the inline confirmation.
test("bubble removes one row with the 同时删除云盘文件 choice", async ({ page }) => {
  await signIn(page, "/?scenario=m5b&chrome=hidden&delayMs=0&bubbleRows=6");
  await anyBall(page).hover();
  const panel = page.getByRole("region", { name: "传输摘要" });
  const row = panel.locator(".mp-bubble-recent-row").filter({ hasText: "滚动任务 1.mkv" });
  await row.hover();
  await panel.getByRole("button", { name: "移除任务 滚动任务 1.mkv" }).click();
  const confirm = page.getByRole("dialog", { name: "删除任务？" });
  await expect(confirm).toBeVisible();
  const files = confirm.getByRole("checkbox", { name: "同时删除云盘文件" });
  await expect(files).not.toBeChecked();
  await files.check();
  await confirm.getByRole("button", { name: "删除并清理文件", exact: true }).click();
  await expect(confirm).toHaveCount(0);
  await expect(panel.getByText("滚动任务 1.mkv", { exact: true })).toHaveCount(0);
});

// BUB-3-02/03: 清除… clears the tab and offers the cloud-file choice.
test("bubble clears the whole tab", async ({ page }) => {
  await signIn(page, "/?scenario=m5b&chrome=hidden&delayMs=0&bubbleRows=6");
  await anyBall(page).hover();
  const panel = page.getByRole("region", { name: "传输摘要" });
  await expect(panel.getByRole("button", { name: "清除…", exact: true })).toBeVisible();
  await panel.getByRole("button", { name: "清除…", exact: true }).click();
  const confirm = page.getByRole("dialog", { name: "清除云端任务？" });
  await expect(confirm.getByRole("checkbox", { name: "同时删除云盘文件" })).not.toBeChecked();
  await confirm.getByRole("button", { name: "确定", exact: true }).click();
  await expect(confirm).toHaveCount(0);
  await expect(panel.locator(".mp-bubble-list")).toHaveCount(0);
  await expect(panel).toContainText("暂无云下载任务");
});