import { expect, test } from "@playwright/test";
import { LOADING_COPY } from "../../src/domain/format";

// R59-F O3 (C6): the loading notice only mounts after 200 ms without data, and a
// page that arrives within that window paints without WAAPI arrival fades.
async function installAnimateSpy(page: import("@playwright/test").Page) {
  await page.addInitScript(() => {
    (window as unknown as { __animateLog: string[] }).__animateLog = [];
    const original = Element.prototype.animate;
    Element.prototype.animate = function (
      this: Element,
      keyframes: Keyframe[],
      options?: KeyframeAnimationOptions | number,
    ) {
      if (this.closest(".mp-file-content-motion") !== null) {
        (window as unknown as { __animateLog: string[] }).__animateLog.push(JSON.stringify(keyframes));
      }
      return original.call(this, keyframes as never, options as never);
    } as typeof Element.prototype.animate;
  });
}

const animateLog = (page: import("@playwright/test").Page) =>
  page.evaluate(() => (window as unknown as { __animateLog: string[] }).__animateLog);

const loadingHeading = (page: import("@playwright/test").Page) =>
  page.getByRole("heading", { name: LOADING_COPY }).first();

test("a folder that answers immediately paints without the loading notice and without arrival fades", async ({ page }) => {
  await page.setViewportSize({ width: 1200, height: 720 });
  await installAnimateSpy(page);
  await page.goto("/?scenario=m2&chrome=hidden&delayMs=0");
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("option").first()).toBeVisible();

  await page.getByRole("option", { name: /旅行照片/ }).dblclick();
  await expect(page.getByRole("heading", { name: "旅行照片" })).toBeVisible();
  await expect(loadingHeading(page)).toHaveCount(0);
  await expect(page.getByRole("option", { name: /灯塔远眺/ })).toBeVisible();
  // Same-tick assertion: no opacity fade was started on the content container or rows.
  expect(await animateLog(page)).toHaveLength(0);
});

test("a slow folder shows the notice only after the 200 ms gate and keeps its arrival fades", async ({ page }) => {
  await page.setViewportSize({ width: 1200, height: 720 });
  await installAnimateSpy(page);
  await page.goto("/?scenario=m2&chrome=hidden&delayMs=500");
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();

  await page.getByRole("option", { name: /旅行照片/ }).dblclick();
  // Within the 200 ms gate the notice must not be mounted yet.
  await expect(loadingHeading(page)).toHaveCount(0);
  await expect
    .poll(() => loadingHeading(page).count(), { timeout: 2_000 })
    .toBeGreaterThan(0);
  await expect(page.getByRole("heading", { name: "旅行照片" })).toBeVisible({ timeout: 5_000 });
  await expect(loadingHeading(page)).toHaveCount(0);
  expect(await animateLog(page)).not.toHaveLength(0);
});
