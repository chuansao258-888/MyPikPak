import { expect, type Page } from "@playwright/test";
import { openM4 } from "./m4-helpers";

export async function openM6(page: Page, mode = "") {
  await openM4(page, `share-lifecycle&shareMode=${mode}`);
}
export async function beginShare(page: Page) {
  await page.getByRole("option", { name: /海边日记/ }).click();
  await page.getByRole("button", { name: "分享", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "分享详情", exact: true });
  await expect(dialog.getByRole("combobox", { name: "有效期" })).toHaveText("永久有效");
  return dialog;
}
export async function chooseExpiration(page: Page, dialog: ReturnType<Page["getByRole"]>, label: string) {
  const select = dialog.getByRole("combobox", { name: "有效期" });
  await select.click();
  await page.getByRole("option", { name: label, exact: true }).click();
}
export const sharesNav = (page: Page) => page.getByRole("navigation").getByRole("button", { name: "我的分享", exact: true });
