import { expect, test, type Page } from "@playwright/test";
import { expectCleanSweep } from "./helpers/header";
import { openM4 } from "./m4-helpers";

const nav = (page: Page, name: string) => page.getByRole("navigation").getByRole("button", { name, exact: true });

// LC-13: the other title rows get the same sweep as the library (lib-ui-r2-nav.spec.ts).
test("LC-13 sweep: files", async ({ page }) => {
  await openM4(page, "m7b");
  await expectCleanSweep(page, "root");
  await page.getByRole("option", { name: /旅行照片/ }).click();
  await expectCleanSweep(page, "one entry selected");
  await page.getByRole("option", { name: /旅行照片/ }).dblclick();
  await expect(page.getByRole("heading", { name: "旅行照片", exact: true })).toBeVisible();
  await expectCleanSweep(page, "inside a folder");
});

test("LC-13 sweep: search results", async ({ page }) => {
  await openM4(page, "m7a");
  await page.getByRole("textbox", { name: "搜索云盘文件、文件夹" }).fill("海");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("heading", { name: "“海” 的搜索结果" })).toBeVisible();
  await expectCleanSweep(page, "results");
  await page.getByRole("option").first().click();
  await expectCleanSweep(page, "one result selected");
});

test("LC-13 sweep: history", async ({ page }) => {
  await openM4(page, "history-list");
  await nav(page, "播放历史").click();
  await expect(page.getByRole("heading", { name: "播放历史", exact: true })).toBeVisible();
  await expectCleanSweep(page, "records");
  await page.getByRole("button", { name: "全选" }).click();
  await expectCleanSweep(page, "all selected");
});

test("LC-13 sweep: transfers", async ({ page }) => {
  await openM4(page, "ui-active-transfers");
  await page.getByRole("navigation").getByRole("button", { name: /传输/ }).click();
  await expect(page.getByRole("heading", { name: "传输", exact: true })).toBeVisible();
  await expectCleanSweep(page, "tasks");
  await page.getByRole("button", { name: "全选" }).click();
  await expectCleanSweep(page, "all selected");
});
