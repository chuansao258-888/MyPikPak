import { expect, test } from "@playwright/test";
import { openLibraryImport } from "./helpers/library";

// UIF-R29 (orchestrator ruling 2026-12-19, Wave 4 screenshot sweep): a shared Input outside a
// form field (here the Library facet picker search inside a menu) shows the shared accent focus
// halo, never the browser's default black outline.
for (const width of [1440, 980]) {
  test(`shared Input focus halo outside form fields at ${width}`, async ({ page }) => {
    await page.setViewportSize({ width, height: width === 980 ? 720 : 900 });
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/?scenario=library&chrome=hidden&delayMs=0", { timeout: 15_000 });
    await page.getByRole("button", { name: "使用 Google 登录" }).click();
    await page.getByRole("button", { name: "影库", exact: true }).click();
    await expect(page.getByRole("heading", { name: "影库", exact: true })).toBeVisible();
    await openLibraryImport(page, width);
    const dialog = page.getByRole("dialog", { name: "导入到影库" });
    await dialog.getByRole("button", { name: "选择 影库示例 A" }).click();
    await dialog.getByRole("button", { name: "导入", exact: true }).click();
    await expect(page.locator(".mp-work-poster-card").first()).toBeVisible();

    await page.locator(".mp-library-facets").getByRole("button", { name: /演员/ }).first().click();
    const input = page.locator(".mp-library-facet-search .mp-input");
    await expect(input).toBeFocused();
    await page.keyboard.type("a");
    const style = await input.evaluate((node) => {
      const computed = getComputedStyle(node);
      return { outlineStyle: computed.outlineStyle, outlineWidth: computed.outlineWidth, boxShadow: computed.boxShadow };
    });
    expect(style.outlineStyle === "none" || style.outlineWidth === "0px").toBe(true);
    expect(style.boxShadow).not.toBe("none");
  });
}
