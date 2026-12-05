import { expect, test, type Page } from "@playwright/test";

const VIEWPORTS = [
  { width: 1440, height: 900 },
  { width: 980, height: 700 },
] as const;

async function installAnimateSpy(page: Page) {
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

test("UX-01: browse navigation indicator overlaps its active item after resizing from 1440 to 980", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/?scenario=large-folder&chrome=hidden&delayMs=0");
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
  const nav = page.locator("nav.mp-nav-list");
  await nav.getByRole("button", { name: "合集" }).click();
  await page.setViewportSize({ width: 980, height: 700 });
  const active = nav.locator('[aria-current="page"]');
  const plate = nav.locator(".mp-nav-indicator");
  await expect.poll(async () => active.evaluate((item) => {
    const indicator = item.closest("nav.mp-nav-list")?.querySelector<HTMLElement>(".mp-nav-indicator");
    if (!indicator) return false;
    const itemBox = item.getBoundingClientRect();
    const plateBox = indicator.getBoundingClientRect();
    return plateBox.top < itemBox.bottom && plateBox.bottom > itemBox.top
      && plateBox.left < itemBox.right && plateBox.right > itemBox.left;
  })).toBe(true);
  await expect(plate).toBeVisible();
});

const animateLog = (page: Page) =>
  page.evaluate(() => (window as unknown as { __animateLog: string[] }).__animateLog);

const loadingHeading = (page: Page) =>
  page.getByRole("heading", { name: "正在读取目录" }).first();

for (const vp of VIEWPORTS) {
  test(`BRW-B02, BRW-B11: fast open (<200ms) has no loading flash or fade, back button restores scroll (${vp.width}x${vp.height})`, async ({ page }) => {
    await page.setViewportSize(vp);
    await page.emulateMedia({ reducedMotion: "reduce" });
    await installAnimateSpy(page);
    await page.goto("/?scenario=large-folder&chrome=hidden&delayMs=0");

    await page.getByRole("button", { name: "使用 Google 登录" }).click();
    await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
    await expect(page.getByRole("option").first()).toBeVisible();
    // Title back button is hidden at root (BRW-B11).
    await expect(page.getByRole("button", { name: "返回上一级" })).toHaveCount(0);

    // Scroll down in root, then enter a folder visible near that scroll offset.
    const scroller = page.getByTestId("content-scroll");
    const targetFolder = page.getByRole("option", { name: /合成目录-0008/ });
    await targetFolder.scrollIntoViewIfNeeded();
    const savedScroll = await scroller.evaluate((el) => {
      if (el.scrollTop === 0) el.scrollTop = 220;
      el.dispatchEvent(new Event("scroll"));
      return el.scrollTop;
    });
    expect(savedScroll).toBeGreaterThan(0);

    await targetFolder.dblclick();
    await expect(page.getByRole("heading", { name: "合成目录-0008" })).toBeVisible();
    await expect(loadingHeading(page)).toHaveCount(0);
    await expect(page.getByRole("option", { name: /子目录文件-01/ })).toBeVisible();
    expect(await animateLog(page)).toHaveLength(0);

    // Title back button is shown inside a subfolder and is 32x32 (BRW-B11).
    const backBtn = page.getByRole("button", { name: "返回上一级" });
    await expect(backBtn).toBeVisible();
    const backBox = await backBtn.boundingBox();
    expect(Math.round(backBox!.width)).toBe(32);
    expect(Math.round(backBox!.height)).toBe(32);

    await backBtn.click();
    await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
    await expect.poll(() => scroller.evaluate((el) => el.scrollTop)).toBe(savedScroll);
  });

  test(`BRW-B02, THC-B05: delayed (500ms) preview shows placeholder only after 200ms (${vp.width}x${vp.height})`, async ({ page }) => {
    await page.setViewportSize(vp);
    await page.goto("/?scenario=m2&chrome=hidden&delayMs=500");

    await page.getByRole("button", { name: "使用 Google 登录" }).click();
    await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible({ timeout: 5_000 });

    await page.getByRole("option", { name: /旅行照片/ }).dblclick();
    // Must not mount before 200ms.
    await expect(loadingHeading(page)).toHaveCount(0);
    // Must appear after 200ms while 500ms request is still pending.
    await expect.poll(() => loadingHeading(page).count(), { timeout: 2_000 }).toBeGreaterThan(0);
    await expect(page.getByRole("heading", { name: "旅行照片", exact: true })).toBeVisible({ timeout: 5_000 });
    await expect(loadingHeading(page)).toHaveCount(0);
  });
}
