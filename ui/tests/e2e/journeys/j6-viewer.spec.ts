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
    const boxesHandle = await page.waitForFunction(() => {
      const placeholder = document.querySelector("img.mp-viewer-image--preview");
      const stage = document.querySelector(".mp-viewer-stage");
      if (!placeholder || !stage || getComputedStyle(placeholder).visibility !== "visible") return null;
      const placeholderBox = placeholder.getBoundingClientRect();
      const stageBox = stage.getBoundingClientRect();
      if (!placeholderBox.width || !placeholderBox.height) return null;
      const style = getComputedStyle(placeholder);
      return {
        placeholder: { x: placeholderBox.x, y: placeholderBox.y, width: placeholderBox.width, height: placeholderBox.height },
        stage: { x: stageBox.x, y: stageBox.y, width: stageBox.width, height: stageBox.height },
        transitionDuration: style.transitionDuration,
      };
    }, null, { timeout: 8_000 });
    const boxes = await boxesHandle.jsonValue();
    await boxesHandle.dispose();
    if (!boxes) throw new Error("Visible placeholder boxes were not captured");
    expect(boxes.transitionDuration).toBe("0s");

    const original = page.locator("img.mp-viewer-image:not(.mp-viewer-image--preview)");
    await expect(original).toBeVisible({ timeout: 3_000 });
    const actual = await original.evaluate((img: HTMLImageElement) => {
      const rect = img.getBoundingClientRect();
      const style = getComputedStyle(img);
      return { x: rect.x, y: rect.y, width: rect.width, height: rect.height,
        naturalWidth: img.naturalWidth, naturalHeight: img.naturalHeight,
        animationName: style.animationName, animationDuration: style.animationDuration };
    });
    expect(actual.naturalWidth).toBeGreaterThan(0);
    expect(actual.naturalHeight).toBeGreaterThan(0);
    const scale = Math.min(boxes.stage.width / actual.naturalWidth, boxes.stage.height / actual.naturalHeight, 1);
    const expected = {
      width: actual.naturalWidth * scale,
      height: actual.naturalHeight * scale,
      x: boxes.stage.x + (boxes.stage.width - actual.naturalWidth * scale) / 2,
      y: boxes.stage.y + (boxes.stage.height - actual.naturalHeight * scale) / 2,
    };
    for (const key of ["x", "y", "width", "height"] as const) {
      expect(Math.abs(boxes.placeholder[key] - actual[key]), `placeholder vs original ${key}`).toBeLessThanOrEqual(1);
      expect(Math.abs(boxes.placeholder[key] - expected[key]), `placeholder fit ${key}`).toBeLessThanOrEqual(1);
      expect(Math.abs(actual[key] - expected[key]), `original fit ${key}`).toBeLessThanOrEqual(1);
    }
    expect(actual.animationName === "none" || actual.animationDuration === "0s").toBe(true);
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

  test(`VWR-B04b: the original enters in 120 ms over the small picture, the stage never shines through (${vp.width}x${vp.height})`, async ({ page }) => {
    await page.setViewportSize(vp);
    await page.emulateMedia({ reducedMotion: "no-preference" });
    // Every frame counts, so the page itself records them: one of the two pictures is opaque in each.
    await page.addInitScript(() => {
      const record = { covered: [] as boolean[], entranceName: "", entranceDuration: "" };
      (window as unknown as { viewerFrames: typeof record }).viewerFrames = record;
      const frame = () => {
        const images = [...document.querySelectorAll<HTMLImageElement>("img.mp-viewer-image")];
        if (images.length > 0 || record.covered.length > 0) {
          record.covered.push(images.some((image) => image.complete && getComputedStyle(image).opacity === "1"));
        }
        const entering = document.querySelector("img.mp-viewer-image--entering");
        if (entering) {
          record.entranceName = getComputedStyle(entering).animationName;
          record.entranceDuration = getComputedStyle(entering).animationDuration;
        }
        requestAnimationFrame(frame);
      };
      requestAnimationFrame(frame);
    });
    await page.goto("/?scenario=viewer-image-ok&imageDelayMs=350&chrome=hidden&delayMs=0");
    await expect(page.locator("img.mp-viewer-image:not(.mp-viewer-image--preview)")).toBeAttached();
    // The small picture is gone once the entrance is over.
    await expect(page.locator("img.mp-viewer-image--preview")).toHaveCount(0);
    const frames = await page.evaluate(() =>
      (window as unknown as { viewerFrames: { covered: boolean[]; entranceName: string; entranceDuration: string } }).viewerFrames);
    expect(frames.entranceName).toBe("mp-viewer-image-fade-in");
    expect(frames.entranceDuration).toBe("0.12s");
    expect(frames.covered.length).toBeGreaterThan(5);
    expect(frames.covered.slice(frames.covered.indexOf(true))).not.toContain(false);
  });

  test(`VWR-B05: unsupported format shows card with 下载 but not 用默认应用打开 (${vp.width}x${vp.height})`, async ({ page }) => {
    await page.setViewportSize(vp);
    await page.goto("/?scenario=viewer-preview-unsupported&chrome=hidden&delayMs=0");

    await expect(page.getByText("此格式暂不支持预览")).toBeVisible();
    await expect(page.getByRole("button", { name: "下载", exact: true })).toBeVisible();
    await expect(page.getByRole("button", { name: "用默认应用打开" })).toHaveCount(0);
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
