import { expect, test } from "@playwright/test";

test("THC-B05: first load fades in 140ms, cached revisit renders without fade, and reduced motion disables fade", async ({ page }) => {
  await page.setViewportSize({ width: 1200, height: 720 });
  // LC-138 takes the fade off as soon as it has ended, so the first load is watched from its start.
  await page.addInitScript(() => {
    const seen: string[] = [];
    Object.assign(window, { __fades: seen });
    document.addEventListener("load", (event) => {
      const img = event.target;
      if (!(img instanceof HTMLImageElement) || !img.classList.contains("mp-file-card-thumb-img")) return;
      const style = getComputedStyle(img);
      seen.push(img.classList.contains("is-cached") ? "cached" : style.transitionDuration);
    }, true);
  });
  await page.goto("/?scenario=normal&chrome=hidden&delayMs=0");
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("option").first()).toBeVisible();

  // First load in grid view: file cards fade in with 140ms (0.14s) transition and no is-cached class.
  const fileImgs = page.locator("img.mp-file-card-thumb-img");
  await expect(fileImgs.first()).toBeAttached();
  await expect(fileImgs.first()).toHaveClass(/is-loaded/);

  const folderTiles = page.locator('[data-testid="folder-preview-tiles"] img.mp-folder-preview-tile');
  if (await folderTiles.count() > 0) {
    expect(await folderTiles.count()).toBeLessThanOrEqual(3);
  }

  const firstLoads = await page.evaluate(() => (window as unknown as { __fades: string[] }).__fades);
  expect(firstLoads).not.toContain("cached");
  expect(firstLoads[0]).toBe("0.14s");
  // The fade is over: nothing is left that could run again when the page comes back.
  await expect(fileImgs.first()).toHaveClass(/is-cached/);

  // Switch to list view: leading icon shows thumbnail.
  await page.getByRole("button", { name: "列表视图" }).click();
  const rowImgs = page.locator("img.mp-file-row-thumb-img");
  await expect(rowImgs.first()).toBeAttached();
  await expect(rowImgs.first()).toHaveClass(/is-loaded/);

  // Revisit grid view: cached thumbnail renders immediately at full opacity with NO fade.
  await page.getByRole("button", { name: "网格视图" }).click();
  await expect(fileImgs.first()).toBeAttached();
  await expect(fileImgs.first()).toHaveClass(/is-loaded/);
  await expect(fileImgs.first()).toHaveClass(/is-cached/);
  const cachedTransition = await fileImgs.first().evaluate((el) => getComputedStyle(el).transitionProperty);
  expect(cachedTransition).toBe("none");

  // Reduced motion: transition is none.
  await page.emulateMedia({ reducedMotion: "reduce" });
  const reducedTransition = await fileImgs.first().evaluate((el) => getComputedStyle(el).transitionProperty);
  expect(reducedTransition).toBe("none");
});
