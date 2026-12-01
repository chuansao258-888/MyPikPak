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
