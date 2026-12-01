import { expect, test, type Page } from "@playwright/test";
import { openM4, trashNav } from "./m4-helpers";

async function checkSelection(page: Page, grid: boolean) {
  const options = page.getByRole("option");
  await expect(options.nth(1)).toBeVisible();
  const selectTwo = async () => {
    await options.nth(0).click();
    await options.nth(1).click({ modifiers: ["Control"] });
    await expect(page.locator('[role="option"][aria-selected="true"]')).toHaveCount(2);
    await expect(page.locator('.mp-selection-bar[data-open="true"]')).toBeVisible();
  };
  await selectTwo();
  await options.last().scrollIntoViewIfNeeded();
  await page.locator(".mp-content-scroll").evaluate((element) => { element.scrollTop = element.scrollHeight; });
  const last = await options.last().boundingBox();
  const scroll = await page.locator(".mp-content-scroll").boundingBox();
  if (!last || !scroll) throw new Error("missing list bounds");
  await page.mouse.click(last.x + 10, Math.min(last.y + last.height + 20, scroll.y + scroll.height - 20));
  await expect(page.locator('[role="option"][aria-selected="true"]')).toHaveCount(0);
  await expect(page.locator('.mp-selection-bar[data-open="true"]')).toHaveCount(0);
  if (grid) {
    await options.first().scrollIntoViewIfNeeded();
    await selectTwo();
    const first = await options.nth(0).boundingBox();
    const second = await options.nth(1).boundingBox();
    if (!first || !second) throw new Error("missing card bounds");
    await page.mouse.click((first.x + first.width + second.x) / 2, first.y + first.height / 2);
    await expect(page.locator('[role="option"][aria-selected="true"]')).toHaveCount(0);
  }
  await options.first().locator(grid ? ".mp-file-card-name" : ".mp-file-row-name").click();
  await expect(page.locator('[role="option"][aria-selected="true"]')).toHaveCount(1);
  await expect(options.first()).toHaveAttribute("aria-selected", "true");
}

test("BRW-B16 Files grid", async ({ page }) => {
  await openM4(page); await page.setViewportSize({ width: 1440, height: 2000 }); await page.getByRole("button", { name: "网格视图" }).click(); await checkSelection(page, true);
});
test("BRW-B16 Files list", async ({ page }) => {
  await openM4(page); await page.setViewportSize({ width: 1440, height: 2000 }); await page.getByRole("button", { name: "列表视图" }).click(); await checkSelection(page, false);
});
test("BRW-B16 Trash", async ({ page }) => {
  await openM4(page); await trashNav(page).click(); await page.getByRole("button", { name: "网格视图" }).click(); await checkSelection(page, true);
});
test("BRW-B16 search results", async ({ page }) => {
  await openM4(page, "m7a");
  await page.getByRole("textbox", { name: "搜索云盘文件、文件夹" }).fill("海");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("heading", { name: "“海” 的搜索结果" })).toBeVisible();
  await page.getByRole("button", { name: "网格视图" }).click();
  await checkSelection(page, true);
});
