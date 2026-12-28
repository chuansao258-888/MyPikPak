import { expect, test, type Page } from "@playwright/test";

const A_IMAGE_ID = "travel-img-1";
const A_MEDIA_IDS = ["travel-img-1", "travel-video-1", "travel-img-2", "travel-img-3"];

async function installFirstFrameProbe(page: Page) {
  await page.addInitScript(() => {
    const state: { snapshot: null | { cached: boolean; loaded: boolean; transition: string } } = { snapshot: null };
    (window as unknown as { __thcB11FirstFrame: typeof state }).__thcB11FirstFrame = state;
    const inspect = () => {
      if (state.snapshot) return;
      const img = document.querySelector<HTMLImageElement>(
        '[data-entry-id="travel-img-1"] img.mp-file-card-thumb-img',
      );
      if (!img) return;
      state.snapshot = {
        cached: img.classList.contains("is-cached"),
        loaded: img.classList.contains("is-loaded"),
        transition: getComputedStyle(img).transitionProperty,
      };
    };
    const observer = new MutationObserver(inspect);
    const start = () => observer.observe(document.body, { childList: true, subtree: true, attributes: true, attributeFilter: ["class"] });
    if (document.body) start();
    else document.addEventListener("DOMContentLoaded", start, { once: true });
  });
}

const thumbnailCalls = (page: Page) =>
  page.evaluate(() => window.previewDriveTest!.thumbnailCalls.map((call) => call.entryId));

/** A -> B -> A; the first frame of the return has A's picture and nothing is asked for again. */
async function expectFlashFreeReturn(page: Page, beforeReturn?: () => Promise<void>) {
  await page.setViewportSize({ width: 1440, height: 900 });
  await installFirstFrameProbe(page);
  await page.goto("/?scenario=pagination&chrome=hidden&delayMs=0&driveTest=1");
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();

  await page.getByRole("option", { name: /旅行照片/ }).dblclick();
  await expect(page.getByRole("heading", { name: "旅行照片" })).toBeVisible();
  const aImage = page.locator(`[data-entry-id="${A_IMAGE_ID}"] img.mp-file-card-thumb-img`);
  await expect(aImage).toHaveClass(/is-loaded/);
  // Every visible tile of A has asked once before leaving; otherwise a slow runner sends
  // the last first-time request after the return and it looks like a repeat.
  await expect.poll(async () => new Set((await thumbnailCalls(page)).filter((id) => A_MEDIA_IDS.includes(id))).size)
    .toBe(A_MEDIA_IDS.length);

  await page.getByRole("option", { name: /海岸与灯塔/ }).dblclick();
  await expect(page.getByRole("heading", { name: "海岸与灯塔" })).toBeVisible();
  await expect(page.locator('[data-entry-id="sub-img-1"] img.mp-file-card-thumb-img')).toHaveClass(/is-loaded/);

  await page.evaluate(() => {
    (window as unknown as { __thcB11FirstFrame: { snapshot: unknown } }).__thcB11FirstFrame.snapshot = null;
  });
  const beforeBack = await thumbnailCalls(page);
  await beforeReturn?.();
  await page.getByRole("button", { name: "返回上一级" }).click();
  await expect(page.getByRole("heading", { name: "旅行照片" })).toBeVisible();

  const firstFrame = async () => page.evaluate(
    () => (window as unknown as { __thcB11FirstFrame: { snapshot: null | { cached: boolean; loaded: boolean; transition: string } } })
      .__thcB11FirstFrame.snapshot,
  );
  await expect.poll(async () => (await firstFrame())?.cached ?? "pending").toBe(true);
  const observed = await firstFrame();
  expect(observed!.loaded).toBe(true);
  expect(observed!.transition).toBe("none");

  const aCountBefore = beforeBack.filter((id) => A_MEDIA_IDS.includes(id)).length;
  await expect
    .poll(async () => (await thumbnailCalls(page)).filter((id) => A_MEDIA_IDS.includes(id)).length)
    .toBe(aCountBefore);
}

test("THC-B11 revisit A -> B -> A paints A's thumbnails in the first frame without re-requesting", async ({ page }) => {
  await expectFlashFreeReturn(page);
});

test("THC-B20 a memory clean-up of the browser between leaving and returning causes no flash", async ({ page }) => {
  const cdp = await page.context().newCDPSession(page);
  await expectFlashFreeReturn(page, async () => {
    for (let pass = 0; pass < 2; pass++) {
      await cdp.send("Memory.simulatePressureNotification", { level: "critical" });
      await page.waitForTimeout(100);
      await cdp.send("HeapProfiler.collectGarbage");
      await page.waitForTimeout(100);
    }
  });
});