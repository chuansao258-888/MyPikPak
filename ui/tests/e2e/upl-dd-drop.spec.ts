import { expect, test, type Page } from "@playwright/test";

// UPL-PR-9 / UPL-R2: Playwright cannot synthesize the native Tauri DragDrop; the preview
// fake IPC exposes window.__mpTestUploadDrop, which emits the same host events.
async function signIn(page: Page, width: number) {
  await page.setViewportSize({ width, height: width < 1000 ? 720 : 900 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto(`/?scenario=m7b&chrome=hidden&delayMs=0`);
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
}

for (const width of [1440, 980]) {
  test(`drop ring + capsule at ${width}: files stay visible, drop enqueues and toasts`, async ({ page }) => {
    await signIn(page, width);
    await page.evaluate(() => window.__mpTestUploadDrop?.({ phase: "over" }));
    const ring = page.locator(".mp-drop-ring");
    const pill = page.locator(".mp-drop-pill");
    await expect(ring).toBeVisible();
    await expect(pill.getByText("松开以上传到「全部文件」")).toBeVisible();
    // TRF-DD04 (UPL-R2): no blur/glass over the content — the ring only outlines the column.
    await expect(ring.evaluate((el) => {
      const cs = getComputedStyle(el);
      return [cs.backdropFilter || "none", cs.getPropertyValue("-webkit-backdrop-filter") || "none"];
    })).resolves.toEqual(["none", "none"]);
    await expect(ring.evaluate((el) => Boolean(el.closest(".mp-scroll-wrap")))).resolves.toBe(true);
    await expect(page.getByRole("option", { name: /旅行照片/ })).toBeVisible();
    // Leave hides both parts.
    await page.evaluate(() => window.__mpTestUploadDrop?.({ phase: "leave" }));
    await expect(ring).toHaveCount(0);
    await expect(pill).toHaveCount(0);
    // Drop: both vanish and the 已加入上传队列 toast appears in the capsule's spot.
    await page.evaluate(() => window.__mpTestUploadDrop?.({ phase: "over" }));
    await expect(ring).toBeVisible();
    await page.evaluate(() => window.__mpTestUploadDrop?.({ drop: { count: 2 } }));
    await expect(page.locator(".mp-toast")).toContainText("已加入上传队列 2 项");
    await expect(ring).toHaveCount(0);
    await expect(pill).toHaveCount(0);
  });
}

test("no drop ring or capsule on the trash page", async ({ page }) => {
  await signIn(page, 1440);
  await page.getByRole("button", { name: "回收站" }).click();
  await expect(page.getByRole("heading", { name: "回收站", exact: true })).toBeVisible();
  await page.evaluate(() => window.__mpTestUploadDrop?.({ phase: "over" }));
  await expect(page.locator(".mp-drop-ring")).toHaveCount(0);
  await expect(page.locator(".mp-drop-pill")).toHaveCount(0);
});

// LC-134: leaving the files page between phase `drop` and `upload_dropped` must not lose the drop.
test("drop survives leaving the files page before the scan finishes (LC-134)", async ({ page }) => {
  await signIn(page, 1440);
  await page.evaluate(() => window.__mpTestUploadDrop?.({ phase: "over" }));
  await expect(page.locator(".mp-drop-ring")).toBeVisible();
  await page.evaluate(() => window.__mpTestUploadDrop?.({ phase: "drop", dropToken: "lc134-e2e-1" }));
  await expect(page.locator(".mp-drop-ring")).toHaveCount(0);
  await expect(page.locator(".mp-toast")).toContainText("正在读取拖入的内容…");
  await page.getByRole("button", { name: "回收站" }).click();
  await expect(page.getByRole("heading", { name: "回收站", exact: true })).toBeVisible();
  await page.evaluate(() => window.__mpTestUploadDrop?.({ drop: { count: 2, dropToken: "lc134-e2e-1" } }));
  await expect(page.locator(".mp-toast")).toContainText("已加入上传队列 2 项");
});
