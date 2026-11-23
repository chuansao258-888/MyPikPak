import { expect, type Page } from "@playwright/test";
import { openM4 } from "./m4-helpers";

export async function openM6(page: Page, mode = "") {
  await openM4(page, `share-lifecycle&shareMode=${mode}`);
}
export async function beginShare(page: Page) {
  await page.getByRole("option", { name: /海边日记/ }).click();
  await page.getByRole("button", { name: "分享", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "分享详情", exact: true });
  await expect(dialog.getByLabel("有效期")).toHaveValue("forever");
  return dialog;
}
export const sharesNav = (page: Page) => page.getByRole("navigation").getByRole("button", { name: "我的分享", exact: true });
