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
  await expect(panel.getByRole("tab", { name: "云下载", exact: true })).toHaveAttribute("aria-selected", "true");
  await expect(panel.getByText("2 个进行中", { exact: true })).toBeVisible();
  await expect(panel.getByText("海边纪录片.mkv", { exact: true })).toBeVisible();
  await expect(panel.getByText("资料包.zip", { exact: true })).toBeVisible();

  await panel.getByRole("tab", { name: "云下载", exact: true }).focus();
  await page.keyboard.press("ArrowRight");
  await expect(panel.getByRole("tab", { name: "本地上传", exact: true })).toHaveAttribute("aria-selected", "true");
  await expect(panel.getByText("暂无本地上传任务", { exact: true })).toBeVisible();
  await page.keyboard.press("End");
  await expect(panel.getByRole("tab", { name: "已完成", exact: true })).toHaveAttribute("aria-selected", "true");
  await expect(panel.getByText("1 个已完成", { exact: true })).toBeVisible();
  await panel.getByRole("button", { name: "1 项失败", exact: true }).click();

  await expect(page.getByRole("heading", { name: "云任务", exact: true })).toBeVisible();
  await expect(page.getByRole("button", { name: "失败", exact: true })).toHaveAttribute("aria-pressed", "true");
  await page.getByRole("button", { name: "加载更多", exact: true }).click();
  await expect(page.getByRole("listitem").filter({ hasText: "失效链接.bin" })).toBeVisible();

  await page.getByRole("navigation").getByRole("button", { name: "全部文件", exact: true }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
  await bubble.hover();
  await expect(panel).toBeVisible();
  await panel.getByRole("tab", { name: "云下载", exact: true }).click();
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
  await panel.getByRole("tab", { name: "本地上传", exact: true }).click();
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

// BUB-2b/2c: multi-select, delete and the 同时删除云盘文件 checkbox.
test("bubble multi-select deletes with the 同时删除云盘文件 choice", async ({ page }) => {
  await signIn(page, "/?scenario=m5b&chrome=hidden&delayMs=0&bubbleRows=6");
  await anyBall(page).hover();
  const panel = page.getByRole("region", { name: "传输摘要" });
  await panel.getByRole("checkbox", { name: "选择任务 滚动任务 1.mkv" }).check();
  await panel.getByRole("checkbox", { name: "选择任务 滚动任务 2.mkv" }).check();
  await expect(panel).toContainText("已选 2 项");

  // BUB-2b: the panel stays pinned while a selection exists.
  await page.mouse.move(40, 40);
  await expect(panel).toBeVisible();

  await panel.getByRole("button", { name: "删除任务", exact: true }).click();
  const confirm = page.getByRole("alertdialog", { name: "删除所选任务？" });
  await expect(confirm).toBeVisible();
  const files = confirm.getByRole("checkbox", { name: "同时删除云盘文件" });
  await expect(files).not.toBeChecked();
  await files.check();
  await confirm.getByRole("button", { name: "确定", exact: true }).click();
  await expect(confirm).toHaveCount(0);
  await expect(panel.getByRole("checkbox", { name: "选择任务 滚动任务 1.mkv" })).toHaveCount(0);
});

// BUB-2d: 全部清除 with the same cloud-file choice.
test("bubble clears the whole tab", async ({ page }) => {
  await signIn(page, "/?scenario=m5b&chrome=hidden&delayMs=0&bubbleRows=6");
  await anyBall(page).hover();
  const panel = page.getByRole("region", { name: "传输摘要" });
  await expect(panel.getByRole("button", { name: "全部清除", exact: true })).toBeVisible();
  await panel.getByRole("button", { name: "全部清除", exact: true }).click();
  const confirm = page.getByRole("alertdialog", { name: "清除云下载任务？" });
  await expect(confirm.getByRole("checkbox", { name: "同时删除云盘文件" })).not.toBeChecked();
  await confirm.getByRole("button", { name: "确定", exact: true }).click();
  await expect(confirm).toHaveCount(0);
  await expect(panel.locator(".mp-bubble-list")).toHaveCount(0);
  await expect(panel).toContainText("暂无云下载任务");
});
