import { expect, test, type Page } from "@playwright/test";

// FB-01 / GATE-A3 (2026-12-19): the whole Files list region from the filter row
// down to the window bottom and out to the right content edge opens the blank
// context menu, even for empty or 2-item folders.

async function signIn(page: Page) {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("/?scenario=normal&chrome=hidden&delayMs=0");
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("option").first()).toBeVisible();
  // Narrow the root list to folders so the empty and two-item fixtures are on screen.
  await page.getByRole("button", { name: "文件夹", exact: true }).click();
  await expect(page.getByRole("option", { name: /空归档夹/ })).toBeVisible();
}

async function assertBlankMenu(page: Page, width: number, label: string) {
  const rootBox = await page.locator(".mp-files-root").boundingBox();
  const scrollBox = await page.locator(".mp-content-scroll").boundingBox();
  if (!rootBox || !scrollBox) throw new Error("missing Files region bounds");
  // The Files region must reach the window bottom (allowing the 84 px list bottom
  // padding reserved for the floating ball) and the right content edge.
  expect(rootBox.x + rootBox.width, `${label}: right edge`).toBeGreaterThanOrEqual(width - 64);
  expect(rootBox.y + rootBox.height, `${label}: bottom edge`)
    .toBeGreaterThanOrEqual(scrollBox.y + scrollBox.height - 90);

  const blankMenu = page.getByRole("menu", { name: "空白处操作" });
  // 1) bottom-right corner of the list region at (rightEdge - 4, bottom - 80).
  const rightEdge = Math.min(rootBox.x + rootBox.width, scrollBox.x + scrollBox.width, width) - 4;
  let bottom = scrollBox.y + scrollBox.height - 80;
  // The floating transfer bubble floats over the bottom-right corner at wide
  // widths; right-click the same right content edge just above it when it does.
  const overBubble = await page.evaluate(
    ({ x, y }) => Boolean(document.elementFromPoint(x, y)?.closest(".mp-bubble-layer")),
    { x: rightEdge, y: bottom },
  );
  if (overBubble) bottom = scrollBox.y + scrollBox.height - 160;
  await page.mouse.click(rightEdge, bottom, { button: "right" });
  await expect(blankMenu, `${label}: right-click at bottom-right`).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(blankMenu).toHaveCount(0);

  // 2) just below the filter chips row.
  const filterBox = await page.locator(".mp-filter-chips").boundingBox();
  if (!filterBox) throw new Error("missing filter row bounds");
  await page.mouse.click(filterBox.x + 40, filterBox.y + filterBox.height + 8, { button: "right" });
  await expect(blankMenu, `${label}: right-click just below filter row`).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(blankMenu).toHaveCount(0);
}

for (const viewport of [
  { width: 1440, height: 900 },
  { width: 980, height: 720 },
]) {
  test(`blank-area context menu covers the full Files surface at ${viewport.width}x${viewport.height}`, async ({ page }) => {
    await page.setViewportSize(viewport);
    await signIn(page);

    // Empty folder: 0 items.
    await page.getByRole("option", { name: /空归档夹/ }).dblclick();
    await expect(page.getByRole("heading", { name: "空归档夹" })).toBeVisible();
    await expect(page.getByText("此文件夹为空")).toBeVisible();
    await assertBlankMenu(page, viewport.width, "empty folder");

    // Back to root, narrow to folders again, then a folder with exactly two items.
    await page.getByRole("navigation", { name: "目录路径" }).getByRole("button", { name: "全部文件" }).click();
    await page.getByRole("button", { name: "文件夹", exact: true }).click();
    await expect(page.getByRole("option", { name: /2026 夏季归档/ })).toBeVisible();
    await page.getByRole("option", { name: /2026 夏季归档/ }).dblclick();
    await expect(page.getByRole("heading", { name: "2026 夏季归档" })).toBeVisible();
    await expect(page.getByRole("option")).toHaveCount(2);
    await assertBlankMenu(page, viewport.width, "two-item folder");
  });
}
