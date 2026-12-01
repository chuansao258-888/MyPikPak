import { expect, test, type Page } from "@playwright/test";

async function openFiles(page: Page) {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/?scenario=normal&chrome=hidden&delayMs=0&driveTest=1");
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("option").first()).toBeVisible();
}

test("UI-R50-R52 animate filter and sort surfaces without moving the content column", async ({ page }) => {
  await openFiles(page);
  const folder = page.getByRole("button", { name: "文件夹", exact: true });
  await folder.click();
  const plate = page.locator(".mp-filter-chip-indicator");
  await expect.poll(() => plate.evaluate((node) => node.getAnimations().some((animation) => animation.playState === "running"))).toBe(true);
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
  // UI-R52/R53: 10px track (6px thumb) after a 10px gap; the scroller bleeds 12px past the column so
  // selected-card rings and shadows are not clipped.
  expect(metrics.gutter).toBe("10px");
  expect(metrics.gap).toBe(10);
  expect(metrics.bleed).toBeGreaterThanOrEqual(12);
  expect(Math.abs(metrics.contentLeft - metrics.chipLeft)).toBeLessThanOrEqual(1);
  expect(Math.abs(metrics.chipLeft - metrics.optionLeft)).toBeLessThanOrEqual(1);
});
