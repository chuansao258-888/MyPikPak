import { expect, test, type Page } from "@playwright/test";
import { open, signIn } from "./fe01-geometry-helpers";
import { openM4, trashNav } from "./m4-helpers";

async function rememberFolder(page: Page) {
  const folder = page.getByRole("option", { name: /旅行照片/ }).first();
  await folder.dblclick();
  await page.getByRole("navigation", { name: "目录路径" }).getByRole("button", { name: "全部文件" }).click();
  await expect(folder).toHaveAttribute("aria-selected", "true");
}

async function selectTwoFiles(page: Page) {
  await page.getByRole("option", { name: /海岸日出/ }).click();
  await page.getByRole("option", { name: /海风剪影/ }).click({ modifiers: ["Control"] });
  return page.getByRole("option", { selected: true }).evaluateAll((rows) => rows.map((row) => row.getAttribute("data-entry-id")).sort());
}

for (const [width, height] of [[1440, 900], [980, 720]] as const) {
  test(`LC-15 batch rename keeps the selected ids and scroll at ${width}`, async ({ page }) => {
    await open(page, width, height, "brn");
    await signIn(page, 16);
    await rememberFolder(page);
    const selected = await selectTwoFiles(page);
    expect(selected).toHaveLength(2);
    const scroll = page.getByTestId("content-scroll");
    const top = await scroll.evaluate((node) => node.scrollTop);
    await page.getByRole("button", { name: "批量重命名…" }).click();
    const dialog = page.getByRole("dialog", { name: "批量重命名" });
    await dialog.getByRole("button", { name: "编号" }).click();
    await dialog.getByRole("button", { name: "重命名 2 项" }).click();
    await expect(page.getByText("已重命名 2 项", { exact: true })).toBeVisible();
    await expect(page.getByRole("option", { name: /海岸日出 [12]\.jpg/ })).toBeVisible();
    await expect(page.getByRole("option", { name: /海风剪影 [12]\.jpg/ })).toBeVisible();
    await expect.poll(() => page.getByRole("option", { selected: true }).evaluateAll((rows) =>
      rows.map((row) => row.getAttribute("data-entry-id")).sort())).toEqual(selected);
    expect(await scroll.evaluate((node) => node.scrollTop)).toBe(top);
  });

  test(`LC-15 permanent trash deletion keeps the Files selection at ${width}`, async ({ page }) => {
    await openM4(page);
    await page.setViewportSize({ width, height });
    await rememberFolder(page);
    const selected = await selectTwoFiles(page);
    expect(selected).toHaveLength(2);
    await trashNav(page).click();
    const deleted = page.getByRole("option").first();
    await deleted.click();
    await page.locator(".mp-content-title-row").getByRole("button", { name: "永久删除", exact: true }).click();
    await page.getByRole("dialog", { name: "永久删除" }).getByRole("button", { name: "永久删除" }).click();
    await expect(page.getByRole("dialog", { name: "永久删除" })).toHaveCount(0);
    await expect(page.getByRole("option")).toHaveCount(6);
    await page.getByRole("navigation").getByRole("button", { name: "全部文件", exact: true }).click();
    await expect.poll(() => page.getByRole("option", { selected: true }).evaluateAll((rows) =>
      rows.map((row) => row.getAttribute("data-entry-id")).sort())).toEqual(selected);
  });
}

