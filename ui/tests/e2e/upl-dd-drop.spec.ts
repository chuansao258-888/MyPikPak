import { expect, test, type Page } from "@playwright/test";

// UPL-PR-9: Playwright cannot synthesize the native Tauri DragDrop; the preview
// fake IPC exposes window.__mpTestUploadDrop, which emits the same host events.
async function signIn(page: Page, width: number) {
  await page.setViewportSize({ width, height: width < 1000 ? 720 : 900 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto(`/?scenario=m7b&chrome=hidden&delayMs=0`);
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
}

for (const width of [1440, 980]) {
  test(`drop overlay at ${width} shows the folder name, drop enqueues and toasts`, async ({ page }) => {
    await signIn(page, width);
    await page.evaluate(() => window.__mpTestUploadDrop?.({ phase: "over" }));
    const overlay = page.locator(".mp-drop-overlay");
    await expect(overlay).toBeVisible();
    await expect(overlay.getByText("松开以上传到「全部文件」")).toBeVisible();
    await expect(overlay.getByText("文件夹会连同里面的文件一起上传")).toBeVisible();
    await page.evaluate(() => window.__mpTestUploadDrop?.({ drop: { count: 2 } }));
    await expect(page.locator(".mp-toast")).toContainText("已添加 2 个上传");
    await expect(overlay).toHaveCount(0);
  });
}

test("no drop overlay on the trash page", async ({ page }) => {
  await signIn(page, 1440);
  await page.getByRole("button", { name: "回收站" }).click();
  await expect(page.getByRole("heading", { name: "回收站", exact: true })).toBeVisible();
  await page.evaluate(() => window.__mpTestUploadDrop?.({ phase: "over" }));
  await expect(page.locator(".mp-drop-overlay")).toHaveCount(0);
});
