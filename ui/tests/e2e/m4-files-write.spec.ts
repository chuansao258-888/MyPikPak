import { expect, test } from "@playwright/test";
import { openM4 } from "./m4-helpers";

test("create conflict retains draft, suggestion fills, and success enters the empty directory", async ({ page }) => {
  await openM4(page);
  await page.getByRole("button", { name: "新建文件夹", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "新建文件夹" });
  const input = dialog.getByRole("textbox");
  const submit = dialog.getByRole("button", { name: "创建" });
  await input.fill("a/b");
  await expect(submit).toBeDisabled();
  await input.fill("旅行照片");
  await submit.click();
  await expect(input).toHaveValue("旅行照片");
  await dialog.getByRole("button", { name: "改用建议名称" }).click();
  await expect(input).toHaveValue("旅行照片(1)");
  await expect(dialog).toBeVisible();
  await submit.click();
  await expect(page.getByRole("heading", { name: "旅行照片(1)" })).toBeVisible();
  await expect(page.getByText("此文件夹为空", { exact: true })).toBeVisible();
});

test("renames and stars in place, and Escape cancels Delete without a write", async ({ page }) => {
  await openM4(page);
  const folder = page.getByRole("option", { name: /旅行照片/ });
  await folder.press("Shift+F10");
  await page.getByRole("menuitem", { name: "重命名" }).click();
  const dialog = page.getByRole("dialog", { name: "重命名" });
  await dialog.getByRole("textbox").fill("新旅行");
  await dialog.getByRole("button", { name: "重命名" }).click();
  const renamed = page.getByRole("option", { name: /新旅行/ });
  await expect(renamed).toBeVisible();
  await renamed.press("Shift+F10");
  await page.getByRole("menuitem", { name: "加星标" }).click();
  await expect(page.getByText("已加星标", { exact: true })).toBeVisible();
  await renamed.click();
  await renamed.press("Delete");
  const confirm = page.getByRole("dialog", { name: "移到回收站" });
  await expect(confirm).toBeVisible();
  await confirm.press("Escape");
  await expect(confirm).toHaveCount(0);
  await expect(renamed).toBeVisible();
});

test("creation exposes a new directory load failure and retry", async ({ page }) => {
  await openM4(page, "m4-create-load-fail");
  await page.getByRole("button", { name: "新建文件夹", exact: true }).click();
  const dialog = page.getByRole("dialog");
  await dialog.getByRole("textbox").fill("重试目录");
  await dialog.getByRole("button", { name: "创建" }).click();
  await expect(page.getByRole("heading", { name: "重试目录" })).toBeVisible();
  await page.getByRole("button", { name: "重试加载", exact: true }).click();
  await expect(page.getByText("此文件夹为空", { exact: true })).toBeVisible();
});
