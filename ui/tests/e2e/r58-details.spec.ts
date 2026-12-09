import { expect, test } from "@playwright/test";
import { expectDialogCentred } from "./helpers/dialog";

test("R58-C DriveDetails renders official FileDetailInfo layout and navigates on location link", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/?scenario=normal&chrome=hidden&delayMs=0&driveTest=1");
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("option").first()).toBeVisible();

  // Open details for a folder.
  await page.getByRole("option", { name: /旅行照片/ }).click();
  await page.getByRole("button", { name: "详细信息" }).click();

  const dialog = page.locator("dialog[data-dialog='file-detail']");
  await expect(dialog).toBeVisible();
  await expectDialogCentred(page, dialog);
  await expect(dialog.locator(".mp-detail-thumb")).toBeVisible();
  await expect(dialog.locator(".mp-detail-name")).toHaveText("旅行照片");
  await expect(dialog.locator(".mp-detail-subtitle")).toHaveText("6 个项目");
  await expect(dialog.getByText("文件位置")).toBeVisible();
  await expect(dialog.getByText("未知")).toHaveCount(0);

  // Clicking the location link navigates and closes the dialog.
  await dialog.locator(".mp-detail-link").click();
  await expect(dialog).toBeHidden();
});
