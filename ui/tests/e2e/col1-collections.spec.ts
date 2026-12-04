import { expect, test } from "@playwright/test";
import { open, signIn } from "./fe01-geometry-helpers";

test("COL-1 collections assign together, remove and undo without trash", async ({ page }) => {
  await open(page, 1440, 900, "m7b");
  await signIn(page, 16);
  await page.getByRole("button", { name: "合集", exact: true }).click();
  for (const name of ["演员", "系列"]) {
    await page.getByRole("button", { name: "新建合集", exact: true }).click();
    await page.getByRole("textbox", { name: "合集名称" }).fill(name);
    await page.getByRole("button", { name: "保存" }).click();
    await expect(page.getByRole("button", { name, exact: true })).toBeVisible();
  }
  await page.getByRole("button", { name: "全部文件", exact: true }).click();
  const item = page.getByRole("option").first();
  const name = (await item.innerText()).split("\n")[0]!.trim();
  await item.click({ button: "right" });
  await page.getByRole("menuitem", { name: "加入合集…" }).click();
  await page.getByRole("checkbox", { name: "演员" }).check();
  await page.getByRole("checkbox", { name: "系列" }).check();
  await page.getByRole("button", { name: "完成" }).click();
  await page.getByRole("button", { name: "合集", exact: true }).click();
  await page.getByRole("button", { name: "演员", exact: true }).click();
  await page.getByRole("option", { name: new RegExp(name) }).click();
  await page.getByRole("button", { name: "移出合集" }).click();
  await page.getByRole("button", { name: "撤销" }).click();
  await expect(page.getByRole("option", { name: new RegExp(name) })).toBeVisible();
  await page.getByRole("option", { name: new RegExp(name) }).click();
  await page.getByRole("button", { name: "移出合集" }).click();
  await page.getByRole("button", { name: "系列", exact: true }).click();
  await page.getByRole("option", { name: new RegExp(name) }).click();
  await page.getByRole("button", { name: "删除云盘原文件" }).click();
  await expect(page.getByRole("dialog").getByRole("button", { name: "移入回收站" })).toBeVisible();
});

test("COL-R10-02 opening a collection folder navigates into it in Files", async ({ page }) => {
  await open(page, 1440, 900, "m7b");
  await signIn(page, 16);
  await page.getByRole("button", { name: "合集", exact: true }).click();
  await page.getByRole("button", { name: "新建合集", exact: true }).click();
  await page.getByRole("textbox", { name: "合集名称" }).fill("片库");
  await page.getByRole("button", { name: "保存" }).click();
  await page.getByRole("button", { name: "全部文件", exact: true }).click();
  await page.getByRole("option", { name: /旅行照片/ }).first().click({ button: "right" });
  await page.getByRole("menuitem", { name: "加入合集…" }).click();
  await page.getByRole("checkbox", { name: "片库" }).check();
  await page.getByRole("button", { name: "完成" }).click();
  await page.getByRole("button", { name: "合集", exact: true }).click();
  await page.getByRole("button", { name: "片库", exact: true }).click();
  const travel = page.getByRole("option", { name: /旅行照片/ });
  await travel.click();
  await travel.dblclick();
  await expect(page.getByRole("heading", { name: "旅行照片", exact: true })).toBeVisible();
});

test("COL-R10-06 collection context menu closes on Escape and restores focus", async ({ page }) => {
  await open(page, 1440, 900, "m7b");
  await signIn(page, 16);
  await page.getByRole("button", { name: "合集", exact: true }).click();
  await page.getByRole("button", { name: "新建合集", exact: true }).click();
  await page.getByRole("textbox", { name: "合集名称" }).fill("右键");
  await page.getByRole("button", { name: "保存" }).click();
  await page.getByRole("button", { name: "全部文件", exact: true }).click();
  const item = page.getByRole("option").first();
  const name = (await item.innerText()).split("\n")[0]!.trim();
  await item.click({ button: "right" });
  await page.getByRole("menuitem", { name: "加入合集…" }).click();
  await page.getByRole("checkbox", { name: "右键" }).check();
  await page.getByRole("button", { name: "完成" }).click();
  await page.getByRole("button", { name: "合集", exact: true }).click();
  await page.getByRole("button", { name: "右键", exact: true }).click();
  const row = page.getByRole("option", { name: new RegExp(name) });
  await row.click();
  await row.click({ button: "right" });
  await expect(page.getByRole("menu", { name: "条目操作" })).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(page.getByRole("menu")).toHaveCount(0);
  await expect(row).toBeFocused();
});
