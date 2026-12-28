import { expect, test } from "@playwright/test";
import { openM4 } from "./m4-helpers";

test("BRW-B13 applies trash, rename, and star before a delayed write settles", async ({ page }) => {
  await openM4(page, "m4-writes", "&writeDelayMs=1500");
  const folder = page.getByRole("option", { name: /旅行照片/ });

  await folder.press("Shift+F10");
  await page.getByRole("menuitem", { name: "重命名" }).click();
  const rename = page.getByRole("dialog", { name: "重命名" });
  await rename.getByRole("textbox").fill("延迟改名");
  await rename.getByRole("button", { name: "重命名" }).click();
  await expect(page.getByRole("option", { name: /延迟改名/ })).toBeVisible({ timeout: 300 });

  const renamed = page.getByRole("option", { name: /延迟改名/ });
  await renamed.press("Shift+F10");
  await page.getByRole("menuitem", { name: "加星标" }).click();
  await expect(renamed.getByLabel("已加星标")).toBeVisible({ timeout: 300 });

  await renamed.click();
  await renamed.press("Delete");
  await expect(renamed).toHaveCount(0, { timeout: 300 });
});

test("BRW-B13 restores a row when the delayed trash write fails", async ({ page }) => {
  await openM4(page, "m4-writes", "&writeDelayMs=1000&writeFailure=trash");
  const folder = page.getByRole("option", { name: /旅行照片/ });
  await folder.click();
  await folder.press("Delete");
  await expect(folder).toHaveCount(0, { timeout: 300 });
  await expect(page.getByRole("option", { name: /旅行照片/ })).toBeVisible({ timeout: 3000 });
});
