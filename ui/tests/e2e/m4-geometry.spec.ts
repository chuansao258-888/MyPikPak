import { expect, test } from "@playwright/test";
import { openM4, trashNav } from "./m4-helpers";

test("trash row and header tools match the adopted shared component geometry", async ({ page }) => {
  await openM4(page);
  await trashNav(page).click();
  const row = page.locator(".mp-file-row").first();
  const tools = page.locator(".mp-trash-header-tools");
  await expect(row).toBeVisible();
  const rowBounds = (await row.boundingBox())!;
  const toolsBounds = (await tools.boundingBox())!;
  expect(Math.abs(rowBounds.height - 56)).toBeLessThanOrEqual(2);
  expect(Math.abs(toolsBounds.height - 32)).toBeLessThanOrEqual(2);
  await expect(tools.locator(".mp-trash-refresh")).toHaveCSS("height", "28px"); // CONS-R9: shared sm refresh
  // TOP-R1 / TOP-R2b (DESIGN-PREF-44): 清空回收站 is no longer a tools-cluster button; it is the
  // title row's page-level action (HeaderActionButton, the summary's 36 px height), placed after
  // the tools and before the selection summary.
  const emptyAction = page.locator(".mp-content-title-row .mp-header-actions .mp-header-action");
  await expect(emptyAction).toHaveText("清空回收站");
  await expect(emptyAction).toHaveCSS("height", "36px");
});

test("create and picker use the adopted dialog and row dimensions", async ({ page }) => {
  await openM4(page);
  await page.getByRole("button", { name: "新建文件夹", exact: true }).click();
  const create = page.getByRole("dialog", { name: "新建文件夹" });
  await expect(create).toBeVisible();
  await expect.poll(async () => Math.abs((await create.boundingBox())!.width - 480)).toBeLessThanOrEqual(2);
  // UI-33: a dialog is as high as its content; the 250 px of before left an empty strip above the buttons.
  expect(Math.abs((await create.boundingBox())!.height - 229)).toBeLessThanOrEqual(2);
  await create.getByRole("button", { name: "取消" }).click();
  await expect(create).toHaveCount(0);
  await page.getByRole("option", { name: /旅行照片/ }).click();
  await page.getByRole("button", { name: "移动到", exact: true }).click();
  const picker = page.getByRole("dialog", { name: "移动到" });
  const source = picker.getByRole("option", { name: "旅行照片" });
  await expect(source).toHaveAttribute("aria-disabled", "true");
  await expect.poll(async () => Math.abs((await picker.boundingBox())!.width - 620)).toBeLessThanOrEqual(2);
  // FB-22 (user 2026-12-19): the picker grew from 321 px to show at least 7 rows (600 px on a 900 px window).
  expect(Math.abs((await picker.boundingBox())!.height - 600)).toBeLessThanOrEqual(2);
  expect(Math.abs((await source.boundingBox())!.height - 54)).toBeLessThanOrEqual(2);
});
