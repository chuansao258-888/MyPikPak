import { expect, test } from "@playwright/test";

test("grid and list show thumbnails, folder cards show up to 3 preview tiles, and reduced motion disables fade", async ({ page }) => {
  await page.setViewportSize({ width: 1200, height: 720 });
  await page.goto("/?scenario=normal&chrome=hidden&delayMs=0");
  await page.getByRole("button", { name: "发起授权登录" }).click();
  await expect(page.getByRole("option").first()).toBeVisible();

  // Grid view: file cards show thumbnails and folder cards with media children show preview tiles.
  const fileImgs = page.locator("img.mp-file-card-thumb-img");
  await expect(fileImgs.first()).toBeAttached();
  await expect(fileImgs.first()).toHaveClass(/is-loaded/);

  const folderTiles = page.locator('[data-testid="folder-preview-tiles"] img.mp-folder-preview-tile');
  if (await folderTiles.count() > 0) {
    expect(await folderTiles.count()).toBeLessThanOrEqual(3);
  }

  // With normal motion, transition duration is 140ms (0.14s).
  const normalTransition = await fileImgs.first().evaluate((el) => getComputedStyle(el).transitionDuration);
  expect(normalTransition).toBe("0.14s");

  // Switch to list view: leading icon shows thumbnail.
  await page.getByRole("button", { name: "列表视图" }).click();
  const rowImgs = page.locator("img.mp-file-row-thumb-img");
  await expect(rowImgs.first()).toBeAttached();
  await expect(rowImgs.first()).toHaveClass(/is-loaded/);

  // Reduced motion: transition is none (0s).
  await page.emulateMedia({ reducedMotion: "reduce" });
  const reducedTransition = await rowImgs.first().evaluate((el) => getComputedStyle(el).transitionProperty);
  expect(reducedTransition).toBe("none");
});
