import { expect, test } from "@playwright/test";
import { openLibraryImport } from "./helpers/library";
import { openM4 } from "./m4-helpers";

for (const width of [1440, 980]) {
  test(`LC-19 finds a deep indexed folder from the library import root at ${width}`, async ({ page }) => {
    await openM4(page, "m7a");
    await page.setViewportSize({ width, height: width === 980 ? 720 : 900 });
    await page.getByRole("navigation").getByRole("button", { name: "影库", exact: true }).click();
    await openLibraryImport(page, width);
    const dialog = page.getByRole("dialog", { name: "导入到影库" });
    await expect(dialog.getByRole("button", { name: "选择 精选原片" })).toHaveCount(0);
    await dialog.getByRole("searchbox", { name: "搜索云盘文件或文件夹" }).fill("精选原片");
    await dialog.getByRole("button", { name: "选择 精选原片" }).click();
    await expect(dialog.getByRole("button", { name: "取消选择 精选原片" })).toHaveAttribute("aria-pressed", "true");
    await expect(dialog.getByRole("button", { name: "导入", exact: true })).toBeEnabled();
  });
}
