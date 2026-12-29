import { expect, test, type Page } from "@playwright/test";
import { open } from "./fe01-geometry-helpers";

async function enterDuplicates(page: Page, width: number, height: number) {
  await open(page, width, height, "duplicates");
  await page.getByRole("button", { name: "使用 Google 登录" }).click({ timeout: 5_000 });
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible({ timeout: 5_000 });
  await page.getByRole("option", { name: /重复视频 A\.mp4/ }).click({ timeout: 5_000 });
  await page.getByRole("option", { name: /重复视频 B\.mp4/ }).click({ modifiers: ["Control"], timeout: 5_000 });
  await page.getByRole("button", { name: "查找重复" }).click({ timeout: 5_000 });
  await expect(page.getByRole("heading", { name: "重复文件" })).toBeVisible({ timeout: 5_000 });
}

async function openRules(page: Page, width: number) {
  if (width <= 1120) {
    await page.getByRole("button", { name: "重复文件筛选" }).click({ timeout: 5_000 });
    await page.getByRole("menuitem", { name: /^\d+ 条$/ }).click({ timeout: 5_000 });
  } else {
    await page.getByRole("button", { name: /^\d+ 条$/ }).click({ timeout: 5_000 });
  }
  const dialog = page.getByRole("dialog", { name: "保留规则" });
  await expect(dialog).toBeVisible({ timeout: 5_000 });
  return dialog;
}

test.describe("LC-110 keep rules", () => {
  for (const [width, height] of [[1440, 900], [980, 720]] as const) {
    test(`open, add, move, save, reason and return (${width}x${height})`, async ({ page }) => {
      test.setTimeout(45_000);
      await enterDuplicates(page, width, height);

      let dialog = await openRules(page, width);
      await expect(dialog.locator(".mp-ordered-rule")).toHaveCount(4);
      await dialog.getByRole("button", { name: "添加规则" }).click({ timeout: 5_000 });
      await page.getByRole("menu", { name: "添加规则" }).getByRole("menuitem", { name: "最近上传的" }).click({ timeout: 5_000 });
      await expect(dialog.locator(".mp-ordered-rule")).toHaveCount(5);

      const added = dialog.locator(".mp-ordered-rule").filter({ hasText: "最近上传的" });
      await added.getByRole("button", { name: "上移" }).click({ timeout: 5_000 });
      await dialog.getByRole("button", { name: "保存" }).click({ timeout: 5_000 });
      await expect(dialog).toBeHidden({ timeout: 5_000 });
      await expect(page.locator(".mp-duplicate-reason").filter({ hasText: "最近上传" }).first()).toBeVisible({ timeout: 5_000 });

      await page.getByRole("button", { name: "返回" }).click({ timeout: 5_000 });
      await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible({ timeout: 5_000 });
      await page.getByRole("option", { name: /重复视频 A\.mp4/ }).click({ timeout: 5_000 });
      await page.getByRole("option", { name: /重复视频 B\.mp4/ }).click({ modifiers: ["Control"], timeout: 5_000 });
      await page.getByRole("button", { name: "查找重复" }).click({ timeout: 5_000 });
      await expect(page.getByRole("heading", { name: "重复文件" })).toBeVisible({ timeout: 5_000 });
      dialog = await openRules(page, width);
      await expect(dialog.locator(".mp-ordered-rule")).toHaveCount(5);
      await expect(dialog.locator(".mp-ordered-rule").filter({ hasText: "最近上传的" })).toBeVisible();
    });
  }
});
