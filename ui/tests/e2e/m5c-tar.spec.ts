import { expect, test } from "@playwright/test";
import { openM4 } from "./m4-helpers";

test("tar pack progresses to completion and shows a failure row", async ({ page }) => {
  await openM4(page, "m5c-tar");
  await page.getByRole("option").first().click();
  await page.getByRole("button", { name: "打包为 tar" }).click();
  const dialog = page.getByRole("dialog", { name: "打包为 tar" });
  await dialog.getByRole("button", { name: "打包" }).click();
  await expect(page.getByText("打包中 · 云端处理")).toBeVisible();
  await expect(page.getByRole("button", { name: "查看" })).toBeVisible();
  await page.getByRole("button", { name: "打包为 tar" }).click();
  await page.getByRole("dialog", { name: "打包为 tar" }).getByRole("textbox").fill("失败.tar");
  await page.getByRole("dialog", { name: "打包为 tar" }).getByRole("button", { name: "打包" }).click();
  await expect(page.getByText("打包失败")).toBeVisible();
});
