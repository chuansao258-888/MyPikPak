import { expect, test, type Page } from "@playwright/test";
import { openLibraryImport } from "./helpers/library";

// H0 lane H-D: header glyph, toolbar import weight and the scrape drawer
// geometry against the pinned block (1440×900 and 980×720 boxes).

async function openLibrary(page: Page, width: number): Promise<void> {
  await page.setViewportSize({ width, height: width === 980 ? 720 : 900 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("/?scenario=library&chrome=hidden&delayMs=0", { timeout: 15_000 });
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await page.getByRole("button", { name: "影库", exact: true }).click();
  await expect(page.getByTestId("library-content-panel")).toBeVisible();
}

async function importSeeds(page: Page, width: number): Promise<void> {
  await openLibraryImport(page, width);
  const dialog = page.getByRole("dialog", { name: "导入到影库" });
  for (const name of ["A", "B"]) await dialog.getByRole("button", { name: `选择 影库示例 ${name}` }).click();
  await dialog.getByRole("button", { name: "导入", exact: true }).click();
  await expect(page.locator(".mp-work-poster-card").first()).toBeVisible();
}

for (const width of [1440, 980]) {
  test(`h0_n4_drawer_starts_below_sticky_block_and_scrim_covers_content at ${width}`, async ({ page }) => {
    const runtimeErrors: string[] = [];
    page.on("pageerror", (error) => runtimeErrors.push(error.message));
    await openLibrary(page, width);
    await importSeeds(page, width);

    // N2 (toolbar exists only above 1120 px): the import control keeps the plus
    // inside the button and its label is not clipped by the fixed width.
    if (width === 1440) {
      const importButton = page.getByRole("button", { name: "导入影库文件夹…", exact: true });
      await expect(importButton.locator('svg[data-icon="plus"]')).toBeVisible();
      const fits = await importButton.evaluate((node) => {
        const icon = node.querySelector("svg");
        const label = node.querySelector("span");
        if (!icon || !label) return false;
        const box = node.getBoundingClientRect();
        const style = getComputedStyle(node);
        const contentLeft = box.left + parseFloat(style.borderLeftWidth) + parseFloat(style.paddingLeft);
        const contentRight = box.right - parseFloat(style.borderRightWidth) - parseFloat(style.paddingRight);
        const iconBox = icon.getBoundingClientRect();
        const labelBox = label.getBoundingClientRect();
        return iconBox.left >= contentLeft - 0.5 && labelBox.right <= contentRight + 0.5;
      });
      expect(fits).toBe(true);
    }

    await page.getByRole("button", { name: "刮削全部未刮削" }).click();
    const panel = page.getByRole("complementary", { name: "刮削预览" });
    await expect(panel.getByText("6 / 6")).toBeVisible();

    const stickyBox = (await page.locator(".mp-library-page .mp-library-sticky").boundingBox())!;
    const contentBox = (await page.getByTestId("library-content-panel").boundingBox())!;
    const panelBox = (await panel.boundingBox())!;
    // N4: the drawer starts below the whole pinned block (title + filter row),
    // never across the status chips or the sort select.
    expect(panelBox.y).toBeGreaterThanOrEqual(stickyBox.y + stickyBox.height - 1);

    const scrim = page.locator(".mp-scrape-scrim");
    await expect(scrim).toHaveCount(1);
    const scrimBox = (await scrim.boundingBox())!;
    // N4: the scrim dims the entire content column under the pinned block — no
    // undimmed first card column.
    expect(scrimBox.x).toBeLessThanOrEqual(contentBox.x + 1);
    expect(scrimBox.x + scrimBox.width).toBeGreaterThanOrEqual(contentBox.x + contentBox.width - 1);
    expect(scrimBox.y).toBeGreaterThanOrEqual(stickyBox.y + stickyBox.height - 1);
    expect(scrimBox.y + scrimBox.height).toBeGreaterThanOrEqual(contentBox.y + contentBox.height - 1);

    expect(runtimeErrors).toEqual([]);
  });
}
