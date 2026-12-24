import { expect, test } from "@playwright/test";
import { openM4, trashNav } from "./m4-helpers";

for (const [width, height] of [[1440, 900], [980, 720]] as const) {
  test(`LC-16 Escape on the sidebar clears only the active page at ${width}`, async ({ page }) => {
    await openM4(page);
    await page.setViewportSize({ width, height });
    const files = page.getByRole("navigation").getByRole("button", { name: "全部文件", exact: true });
    const rootFile = page.getByRole("option", { name: /海岸日出/ });
    await rootFile.click();
    await trashNav(page).click();
    await page.getByRole("option").first().click();
    await files.click();
    await expect(rootFile).toHaveAttribute("aria-selected", "true");
    await expect(files).toBeFocused();
    await page.keyboard.press("Escape");
    await expect(rootFile).toHaveAttribute("aria-selected", "false");
    await trashNav(page).click();
    await expect(page.getByRole("option", { selected: true })).toHaveCount(1);
  });
}

