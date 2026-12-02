import { expect, test } from "@playwright/test";
import { open, signIn } from "./fe01-geometry-helpers";

test("PIN-1e pin from context menu sorts first and unpins from sidebar", async ({ page }) => {
  await open(page, 1440, 900, "m5b");
  await signIn(page, 16);
  const options = page.getByRole("option");
  await expect(options.nth(1)).toBeVisible();
  const name = (await options.nth(1).innerText()).split("\n")[0]!.trim();
  await options.nth(1).click({ button: "right" });
  await page.getByRole("menuitem", { name: "固定", exact: true }).click();
  const section = page.getByRole("region", { name: "已固定" });
  await expect(section.getByRole("button", { name, exact: true })).toBeVisible();
  await expect(options.first()).toContainText(name);
  await section.getByRole("button", { name: `取消固定 ${name}` }).click();
  await expect(section).toHaveCount(0);
});
