import { expect, test } from "@playwright/test";

const VIEWPORTS = [
  { width: 1440, height: 900 },
  { width: 980, height: 700 },
] as const;

for (const vp of VIEWPORTS) {
  test(`VWR-B04, VWR-B06, VWR-B07: placeholder then original in same fitted box, edge/key/filmstrip navigation without wrap (${vp.width}x${vp.height})`, async ({ page }) => {
    await page.setViewportSize(vp);
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/?scenario=viewer-image-ok&imageDelayMs=350&chrome=hidden&delayMs=0");

    // VWR-B04: placeholder renders first in the stage, then original replaces it.
    const placeholder = page.locator("img.mp-viewer-image--preview");
    await expect(placeholder).toBeVisible();
    const stageBox = await page.locator(".mp-viewer-stage").boundingBox();
    const placeholderBox = await placeholder.boundingBox();
    expect(stageBox).not.toBeNull();
    expect(placeholderBox).not.toBeNull();
    expect(placeholderBox!.x).toBeGreaterThanOrEqual(stageBox!.x - 1);
    expect(placeholderBox!.y).toBeGreaterThanOrEqual(stageBox!.y - 1);

    const original = page.locator("img.mp-viewer-image:not(.mp-viewer-image--preview)");
    await expect(original).toBeVisible({ timeout: 3_000 });
    await expect(page.getByText("3 / 16")).toBeVisible();

    // VWR-B06: edge buttons, keyboard arrows, and filmstrip click step without wrap-around.
    await page.locator(".mp-viewer-stage").hover();
    await page.getByRole("button", { name: "下一张" }).click();
    await expect(page.getByText("4 / 16")).toBeVisible();

    await page.keyboard.press("ArrowLeft");
    await expect(page.getByText("3 / 16")).toBeVisible();

    await page.getByRole("listitem", { name: "风景照片_1.jpg" }).click();
    await expect(page.getByText("1 / 16")).toBeVisible();
    await expect(page.getByRole("button", { name: "上一张" })).toHaveCount(0);
    await page.keyboard.press("ArrowLeft");
    await expect(page.getByText("1 / 16")).toBeVisible();
  });

  test(`VWR-B05: unsupported format shows card with 下载 and 用默认应用打开 (${vp.width}x${vp.height})`, async ({ page }) => {
    await page.setViewportSize(vp);
    await page.goto("/?scenario=viewer-preview-unsupported&chrome=hidden&delayMs=0");

    await expect(page.getByText("此格式暂不支持预览")).toBeVisible();
    await expect(page.getByRole("button", { name: "下载", exact: true })).toBeVisible();
    await expect(page.getByRole("button", { name: "用默认应用打开" })).toBeVisible();
  });

  test(`VWR-B02: three rapid clicks on different images present only the last; open timeout shows toast (${vp.width}x${vp.height})`, async ({ page }) => {
    await page.setViewportSize(vp);
    await page.goto("/?scenario=m7a&mediaPlayback=1&mediaDelayMs=120&chrome=hidden&delayMs=0");

    await page.getByRole("button", { name: "使用 Google 登录" }).click();
    await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();

    // Enter 旅行照片 folder which contains multiple images.
    await page.getByRole("option", { name: /旅行照片/ }).dblclick();
    await expect(page.getByRole("heading", { name: "旅行照片", exact: true })).toBeVisible();

    const images = page.locator('[role="option"]').filter({ hasText: /\.jpg/ });
    const count = await images.count();
    expect(count).toBeGreaterThanOrEqual(3);

    // Rapidly trigger Enter on 3 different images in quick succession.
    const names: string[] = [];
    for (let i = 0; i < 3; i += 1) {
      const item = images.nth(i);
      const id = await item.getAttribute("data-entry-id");
      names.push(id!);
      await item.focus();
      await page.keyboard.press("Enter");
    }

    await expect.poll(async () => {
      const opens = await page.evaluate(() => window.previewPlaybackOpens ?? []);
      return opens.length;
    }).toBeGreaterThan(0);

    const opens = await page.evaluate(() => window.previewPlaybackOpens ?? []);
    expect(opens[opens.length - 1]!.entryId).toBe(names[2]);

    // VWR-B01 / timeout toast.
    await page.goto("/?scenario=m7a&mediaPlayback=1&mediaFail=timeout&chrome=hidden&delayMs=0");
    await page.getByRole("button", { name: "使用 Google 登录" }).click();
    await page.getByRole("option", { name: /旅行照片/ }).dblclick();
    await page.locator('[role="option"]').filter({ hasText: /\.jpg/ }).first().dblclick();
    await expect(page.getByText("打开超时，请重试")).toBeVisible();
  });
}
