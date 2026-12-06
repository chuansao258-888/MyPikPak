import { mkdir } from "node:fs/promises";
import path from "node:path";
import { expect, test } from "@playwright/test";
import { open, settle } from "./fe01-geometry-helpers";

const shotsDir = path.resolve(import.meta.dirname, "../../../.shots");

for (const width of [1440, 980]) {
  test(`UI-REV-1 settings header geometry and screenshots (${width}px)`, async ({ page }) => {
    await mkdir(shotsDir, { recursive: true });
    await page.emulateMedia({ reducedMotion: "reduce" });
    await open(page, width, 900, "m7b");
    await page.getByRole("button", { name: "使用 Google 登录" }).click();
    await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
    await expect(page.getByRole("button", { name: "清理空间" })).toHaveCount(0);
    await page.screenshot({ path: path.join(shotsDir, `ui-rev-1-sidebar-${width}.png`) });

    if (width === 980) await page.setViewportSize({ width: 1440, height: 900 });
    await page.getByRole("button", { name: "设置" }).click();
    const dialog = page.getByRole("dialog", { name: "设置" });
    await expect(dialog).toBeVisible();
    if (width === 980) await page.setViewportSize({ width, height: 900 });
    await dialog.getByRole("button", { name: "外观" }).click();
    await settle(page);

    const geometry = await dialog.evaluate((element) => {
      const box = (selector: string) => {
        const rect = element.querySelector<HTMLElement>(selector)!.getBoundingClientRect();
        return { x: rect.x, y: rect.y, width: rect.width, height: rect.height };
      };
      const dialogRect = element.getBoundingClientRect();
      return {
        dialog: { x: dialogRect.x, y: dialogRect.y, width: dialogRect.width, height: dialogRect.height },
        navHeader: box(".mp-settings-nav-header"),
        title: box(".mp-settings-title"),
        firstCategory: box(".mp-settings-nav-item"),
        categoryHeading: box(".mp-settings-category-heading"),
      };
    });
    expect(Math.abs(geometry.dialog.height - 484)).toBeLessThanOrEqual(1);
    expect(Math.abs(geometry.navHeader.y - (geometry.dialog.y + 18))).toBeLessThanOrEqual(1);
    expect(Math.abs(geometry.navHeader.height - 36)).toBeLessThanOrEqual(1);
    expect(Math.abs(geometry.title.y - (geometry.dialog.y + 18))).toBeLessThanOrEqual(1);
    expect(Math.abs(geometry.firstCategory.y - (geometry.dialog.y + 54))).toBeLessThanOrEqual(1);
    expect(Math.abs(geometry.categoryHeading.y - (geometry.dialog.y + 20))).toBeLessThanOrEqual(1);
    await page.screenshot({ path: path.join(shotsDir, `ui-rev-1-settings-appearance-${width}.png`) });
  });
}
