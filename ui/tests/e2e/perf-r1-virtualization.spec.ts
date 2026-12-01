import { expect, test } from "@playwright/test";

test("large synthetic folder virtualizes, scrolls, and moves keyboard focus to an off-screen item into view", async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 720 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("/?scenario=large-folder&chrome=hidden&delayMs=0");

  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  const options = page.getByRole("option");
  await expect(options.first()).toBeVisible();

  // Virtualized DOM count should be far smaller than the 1,000 loaded items
  const initialCount = await options.count();
  expect(initialCount).toBeGreaterThan(0);
  expect(initialCount).toBeLessThan(120);
  await expect(options.first()).toHaveAttribute("aria-setsize", "1000");

  // Scroll the folder down and verify scroll-edge blur activates and window shifts
  const scroll = page.getByTestId("content-scroll");
  await scroll.evaluate((node) => {
    node.scrollTop = 4000;
    node.dispatchEvent(new Event("scroll"));
  });
  await expect(page.getByTestId("scroll-edge")).toHaveClass(/mp-scroll-edge--visible/);
  await expect(page.locator("[data-entry-id='large-item-0']")).toHaveCount(0);

  // Focus the last currently rendered option (which is below the viewport in overscan),
  // then move focus down via keyboard to an off-screen item and verify it scrolls into view.
  const currentLast = options.last();
  const currentLastPos = Number(await currentLast.getAttribute("aria-posinset"));
  await currentLast.focus();
  await page.keyboard.press("ArrowDown");

  const nextFocused = page.locator(`[aria-posinset="${currentLastPos + 1}"]`);
  await expect(nextFocused).toBeFocused();
  const scrollBox = await scroll.boundingBox();
  const nextBox = await nextFocused.boundingBox();
  expect(scrollBox).not.toBeNull();
  expect(nextBox).not.toBeNull();
  expect(nextBox!.y).toBeGreaterThanOrEqual(scrollBox!.y - 2);
  expect(nextBox!.y + nextBox!.height).toBeLessThanOrEqual(scrollBox!.y + scrollBox!.height + 2);

  // Jump to the very last item (far off-screen) with End and verify it is focused and in view
  await page.keyboard.press("End");
  const lastItem = page.locator("[data-entry-id='large-item-999']");
  await expect(lastItem).toBeFocused();
  await expect(lastItem).toHaveAttribute("aria-posinset", "1000");
  const lastBox = await lastItem.boundingBox();
  expect(lastBox).not.toBeNull();
  expect(lastBox!.y).toBeGreaterThanOrEqual(scrollBox!.y - 2);
  expect(lastBox!.y + lastBox!.height).toBeLessThanOrEqual(scrollBox!.y + scrollBox!.height + 2);
});
