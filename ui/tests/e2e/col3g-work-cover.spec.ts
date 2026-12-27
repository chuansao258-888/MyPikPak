import { expect, test, type Page, type TestInfo } from "@playwright/test";
import { mkdirSync } from "node:fs";
import { resolve } from "node:path";

// COL-3g preview fixtures: the image-cover "original" is 1600x1000 and a
// SIZE_LARGE video-frame thumbnail is 960x540 (ui/preview/scenarios).
const ORIGINAL_WIDTH = 1600;
const LARGE_WIDTH = 960;

const stage = (page: Page) => page.locator(".mp-cinema-stage");
const heading = (page: Page, name: string) => stage(page).getByRole("heading", { name, exact: true, level: 1 });
// LIB-B28: the hosted lists title is an h2; the work hero keeps its h1.
const collectionHeading = (page: Page, name: string) => stage(page).getByRole("heading", { name, exact: true, level: 2 });
const shelf = (page: Page) => stage(page).getByRole("button", { name: /^私人影库 .*部作品/ });

async function start(page: Page, width: number, height: number) {
  await page.setViewportSize({ width, height });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto(`/?scenario=col3-cinema&chrome=hidden&delayMs=0&driveTest=1`, { timeout: 12_000 });
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
  await page.getByRole("button", { name: "影库", exact: true }).click();
    await page.getByRole("button", { name: "片单", exact: true }).click();
  await expect(collectionHeading(page, "全部片单")).toBeVisible();
  await expect(shelf(page)).toBeVisible();
  // ca6bbf7d unified card opening to double-click.
  await shelf(page).dblclick();
  await expect(collectionHeading(page, "私人影库")).toBeVisible();
  await expect(page.locator(".mp-work-poster-card").first()).toBeVisible();
}

// LIB-B04: hosted 片单 wall viewport is shorter; virtualized rows need a scroll to mount.
async function openPoster(page: Page, title: string) {
  const poster = page.locator(".mp-work-poster-title").getByText(title, { exact: true });
  await expect.poll(async () => {
    if (await poster.count()) return true;
    await page.locator(".mp-collections-scroll").evaluate((element) => {
      element.scrollTop += Math.max(240, element.clientHeight - 160);
    });
    return false;
  }, { timeout: 10_000, intervals: [120] }).toBe(true);
  await poster.dblclick();
  await expect(heading(page, title)).toBeVisible();
}

function heroShot(_testInfo: TestInfo, name: string) {
  const dir = resolve(process.cwd(), "dist/playwright/col-3g");
  mkdirSync(dir, { recursive: true });
  return resolve(dir, `${name}.png`);
}

for (const { width, height } of [{ width: 1440, height: 900 }, { width: 980, height: 720 }]) {
  test(`col_3g_image_cover_hero_shows_original_at_${width}`, async ({ page }, testInfo) => {
    await start(page, width, height);
    await openPoster(page, "电影作品 02");
    const hero = stage(page).locator(".mp-work-cover");
    await expect(hero.locator("img.mp-cover-foreground")).not.toHaveCount(0);
    const sharp = hero.locator(".mp-work-cover-sharp");
    await expect(sharp).toBeVisible();
    const sharpImage = sharp.locator("img.mp-cover-foreground").last();
    await expect(async () => {
      expect(await sharpImage.evaluate((element) => (element as HTMLImageElement).naturalWidth)).toBe(ORIGINAL_WIDTH);
    }).toPass({ timeout: 8_000 });
    await expect(sharp).toHaveClass(/is-ready/);
    // COL-3g-3: the grid layer keeps painting underneath — no placeholder flash.
    await expect(hero.locator(".mp-work-cover-sharp")).toHaveCount(1);
    expect(await hero.locator(".mp-cover-placeholder").count()).toBe(0);
    const calls = await page.evaluate(() => window.previewDriveTest!.coverImageCalls.filter((call) => call.entryId === "col3-work-2-cover").length);
    expect(calls).toBe(1);
    await hero.screenshot({ path: heroShot(testInfo, `col-3g-hero-image-${width}`), animations: "disabled", timeout: 10_000 });
    await page.screenshot({ path: heroShot(testInfo, `col-3g-work-page-${width}`), animations: "disabled", timeout: 10_000 });
  });

  test(`col_3g_video_frame_cover_requests_large_at_${width}`, async ({ page }, testInfo) => {
    await start(page, width, height);
    await openPoster(page, "电影作品 01");
    const hero = stage(page).locator(".mp-work-cover");
    await expect(hero.locator(".mp-work-cover-sharp")).toBeVisible();
    const sharpImage = hero.locator(".mp-work-cover-sharp img.mp-cover-foreground").last();
    await expect(async () => {
      expect(await sharpImage.evaluate((element) => (element as HTMLImageElement).naturalWidth)).toBe(LARGE_WIDTH);
    }).toPass({ timeout: 8_000 });
    const largeCalls = await page.evaluate(() => window.previewDriveTest!.thumbnailCalls.filter((call) => call.size === "large" && call.entryId === "col3-work-1-video-1").length);
    expect(largeCalls).toBe(1);
    // A video-frame work must not spend a cover-original request (COL-3g-2).
    const coverCalls = await page.evaluate(() => window.previewDriveTest!.coverImageCalls.length);
    expect(coverCalls).toBe(0);
    await hero.screenshot({ path: heroShot(testInfo, `col-3g-hero-large-${width}`), animations: "disabled", timeout: 10_000 });
  });
}
