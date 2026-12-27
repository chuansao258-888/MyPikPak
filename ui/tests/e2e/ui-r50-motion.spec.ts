import { expect, test, type Page } from "@playwright/test";

async function openFiles(page: Page, scenario = "normal") {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto(`/?scenario=${scenario}&chrome=hidden&delayMs=0&driveTest=1`);
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("option").first()).toBeVisible();
}

test("UI-R50-R52 animate filter and sort surfaces without moving the content column", async ({ page }) => {
  await openFiles(page);
  const folder = page.getByRole("button", { name: "文件夹", exact: true });
  const plate = page.locator(".mp-filter-chip-indicator");
  // Watched in every frame from before the click: the motion is shorter than two looks from outside can be apart.
  await plate.evaluate((node) => {
    const seen = window as unknown as { plateMoved?: boolean };
    const look = () => { if (node.getAnimations().some((animation) => animation.playState === "running")) seen.plateMoved = true; else requestAnimationFrame(look); };
    look();
  });
  expect(await page.evaluate(() => Boolean((window as unknown as { plateMoved?: boolean }).plateMoved)), "nothing moves before the click").toBe(false);
  await folder.click();
  await expect.poll(() => page.evaluate(() => Boolean((window as unknown as { plateMoved?: boolean }).plateMoved))).toBe(true);
  await expect.poll(async () => {
    const [indicator, chip] = await Promise.all([plate.boundingBox(), folder.boundingBox()]);
    return indicator && chip ? Math.abs(indicator.x - chip.x) <= 1 && Math.abs(indicator.width - chip.width) <= 1 : false;
  }).toBe(true);

  const sort = page.getByRole("button", { name: "排序", exact: true });
  await sort.click();
  const popover = page.locator(".mp-sort-popover");
  await expect.poll(() => popover.evaluate((node) => node.getAnimations().some((animation) => animation.playState === "running"))).toBe(true);
  await page.keyboard.press("Escape");
  await expect(popover).toHaveCount(0);
  await expect(sort).toBeFocused();

  const metrics = await page.evaluate(() => {
    const scroller = document.querySelector<HTMLElement>(".mp-content-scroll")!;
    const chip = document.querySelector<HTMLElement>(".mp-filter-chip")!;
    const option = document.querySelector<HTMLElement>("[role=option]")!;
    const scrollBox = scroller.getBoundingClientRect();
    const chipBox = chip.getBoundingClientRect();
    const optionBox = option.getBoundingClientRect();
    return {
      gutter: getComputedStyle(scroller, "::-webkit-scrollbar").width,
      thumb: getComputedStyle(scroller, "::-webkit-scrollbar-thumb").borderLeftWidth,
      gap: parseFloat(getComputedStyle(scroller).paddingRight)
        + parseFloat(getComputedStyle(scroller, "::-webkit-scrollbar-thumb").borderLeftWidth),
      bleed: optionBox.left - scrollBox.left,
      contentLeft: scrollBox.left + parseFloat(getComputedStyle(scroller).paddingLeft),
      chipLeft: chipBox.left,
      optionLeft: optionBox.left,
    };
  });
  // UI-R52/R53, UI-19: 10px track after a 10px gap, 6px thumb in its middle (one rule for all lists); the scroller bleeds 12px past the column so
  // selected-card rings and shadows are not clipped.
  expect(metrics.gutter).toBe("10px");
  expect(metrics.gap).toBe(12);
  expect(metrics.bleed).toBeGreaterThanOrEqual(12);
  expect(Math.abs(metrics.contentLeft - metrics.chipLeft)).toBeLessThanOrEqual(1);
  expect(Math.abs(metrics.chipLeft - metrics.optionLeft)).toBeLessThanOrEqual(1);
});

test("UI-R61 A2 the scrollbar of a page never runs behind the floating toolbar", async ({ page }) => {
  await openFiles(page, "m7a");
  // Where the track of the visible scrollbar starts, against the lower edge of the toolbar.
  const clearance = () => page.evaluate(() => {
    const scroller = document.querySelector<HTMLElement>(".mp-content-scroll")!;
    const start = scroller.getBoundingClientRect().top + parseFloat(getComputedStyle(scroller, "::-webkit-scrollbar-track").marginTop);
    return start - document.querySelector(".mp-toolbar")!.getBoundingClientRect().bottom;
  });
  const nav = page.getByRole("navigation", { name: "主导航" });
  for (const name of ["全部文件", "传输", "我的分享", "已加星标"]) {
    await nav.getByRole("button", { name, exact: true }).click();
    await expect.poll(clearance, name).toBeGreaterThanOrEqual(-1);
    // Not lower than needed either: a fixed title row lies between, everything else starts at the toolbar.
    const title = await page.locator(".mp-scroll-wrap--pinned .mp-pinned-header-slot").count();
    expect(await clearance(), name).toBeLessThanOrEqual(title ? 80 : 1);
  }
});
