import { expect, test, type Page } from "@playwright/test";
import { openLibraryImport } from "./helpers/library";

async function enterLibrary(page: Page, width: number): Promise<void> {
  await page.setViewportSize({ width, height: width === 980 ? 720 : 900 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("/?scenario=library&chrome=hidden&delayMs=0", { timeout: 15_000 });
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await page.getByRole("button", { name: "影库", exact: true }).click();
  await expect(page.getByRole("heading", { name: "影库", exact: true })).toBeVisible();
}

async function importRoots(page: Page, width: number): Promise<void> {
  await openLibraryImport(page, width);
  const dialog = page.getByRole("dialog", { name: "导入到影库" });
  await expect(dialog).toBeVisible();
  await dialog.getByRole("button", { name: "选择 影库示例 A" }).click();
  await dialog.getByRole("button", { name: "选择 影库示例 B" }).click();
  await dialog.getByRole("button", { name: "导入", exact: true }).click();
  await expect(page.locator(".mp-work-poster-card").first()).toBeVisible();
}

async function openWork(page: Page, id: string): Promise<void> {
  const card = page.locator(`.mp-work-poster-card[data-work-id="${id}"]`);
  await card.scrollIntoViewIfNeeded();
  await page.waitForTimeout(150);
  await card.locator(".mp-work-poster-title").dblclick();
  await expect(page.locator(".mp-work-cover")).toBeVisible();
}

async function coverRatio(page: Page): Promise<number> {
  const value = await page.locator(".mp-work-cover").evaluate((node) => node.style.getPropertyValue("--cover-ratio"));
  return Number.parseFloat(value);
}

async function backToWall(page: Page): Promise<void> {
  await page.getByTestId("library-content-panel").getByRole("navigation", { name: "面包屑" }).getByRole("button").first().click();
  await expect(page.locator(".mp-work-poster-wall")).toBeVisible();
}

test("lur2_work_page_fits_one_screen_1440", async ({ page }) => {
  test.setTimeout(90_000);
  const runtimeErrors: string[] = [];
  page.on("pageerror", (error) => runtimeErrors.push(error.stack ?? error.message));
  await enterLibrary(page, 1440);
  await importRoots(page, 1440);
  const panel = page.getByTestId("library-content-panel");

  // LUR2-1/R14: landscape cover (800×538) — frame keeps the natural ratio and
  // the first video row stays inside the 1440×900 screen.
  await openWork(page, "lib-work-40");
  await expect.poll(() => coverRatio(page)).toBeGreaterThan(1.4);
  expect(Math.abs((await coverRatio(page)) - 800 / 538)).toBeLessThan(0.02);
  const coverBox = (await page.locator(".mp-work-cover").boundingBox())!;
  expect(Math.abs(coverBox.width / coverBox.height - 800 / 538)).toBeLessThan(0.03);
  const reel = panel.locator(".mp-work-reel").first();
  await expect(reel).toBeVisible();
  const reelBox = (await reel.boundingBox())!;
  expect(reelBox.y).toBeGreaterThanOrEqual(0);
  expect(reelBox.y + reelBox.height).toBeLessThanOrEqual(900);
  expect(await panel.evaluate((node) => node.scrollWidth <= node.clientWidth + 1)).toBe(true);

  await backToWall(page);

  // Portrait cover (420×600) is capped at 480 px and centred; the video row is
  // still on the first screen.
  await openWork(page, "lib-work-39");
  await expect.poll(() => coverRatio(page)).toBeLessThan(1);
  expect(Math.abs((await coverRatio(page)) - 420 / 600)).toBeLessThan(0.02);
  const portraitBox = (await page.locator(".mp-work-cover").boundingBox())!;
  expect(portraitBox.height).toBeLessThanOrEqual(481);
  expect(Math.abs(portraitBox.width / portraitBox.height - 420 / 600)).toBeLessThan(0.03);
  const portraitReel = (await panel.locator(".mp-work-reel").first().boundingBox())!;
  expect(portraitReel.y + portraitReel.height).toBeLessThanOrEqual(900);
  expect(runtimeErrors).toEqual([]);

  // R14: 980×720 only has to avoid overflow.
  await backToWall(page);
  await page.setViewportSize({ width: 980, height: 720 });
  await openWork(page, "lib-work-39");
  await expect.poll(() => coverRatio(page)).toBeLessThan(1);
  expect(await panel.evaluate((node) => node.scrollWidth <= node.clientWidth + 1)).toBe(true);
  expect(runtimeErrors).toEqual([]);
});

test("lur2_incomplete_card_icon_visible", async ({ page }) => {
  test.setTimeout(90_000);
  for (const width of [1440, 980]) {
    await enterLibrary(page, width);
    await importRoots(page, width);
    await openWork(page, "lib-work-40");
    const card = page.locator('[data-testid="incomplete-writes"]');
    await expect(card).toBeVisible();
    await expect(card).toContainText("写入未完成");
    const icon = await card.evaluate((node) => {
      const style = window.getComputedStyle(node, "::before");
      return { content: style.content, width: style.width, height: style.height, background: style.backgroundColor };
    });
    expect(icon.content).toContain("!");
    expect(Number.parseFloat(icon.width)).toBeGreaterThanOrEqual(16);
    expect(Number.parseFloat(icon.height)).toBeGreaterThanOrEqual(16);
    expect(icon.background).not.toBe("rgba(0, 0, 0, 0)");
  }
});
