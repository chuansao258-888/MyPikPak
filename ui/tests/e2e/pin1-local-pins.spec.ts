import { expect, test } from "@playwright/test";
import { open, signIn } from "./fe01-geometry-helpers";

test("PIN-1-R1 pin sorts first and the pinned list lives in the content area", async ({ page }) => {
  await open(page, 1440, 900, "m5b");
  await signIn(page, 16);
  const nav = page.getByRole("navigation", { name: "主导航" });
  const options = page.getByRole("option");
  await expect(options.nth(1)).toBeVisible();
  const name = (await options.nth(1).innerText()).split("\n")[0]!.trim();
  await options.nth(1).click({ button: "right" });
  await page.getByRole("menuitem", { name: "固定", exact: true }).click();
  await expect(options.first()).toContainText(name);
  // PIN-1-R1: one normal sidebar entry, no per-pin entries.
  await expect(nav.getByRole("button", { name: "已固定", exact: true })).toHaveCount(1);
  await expect(nav.getByRole("region", { name: "已固定" })).toHaveCount(0);
  await nav.getByRole("button", { name: "已固定", exact: true }).click();
  const region = page.getByRole("region", { name: "已固定" });
  await expect(region.getByRole("option", { name })).toBeVisible();
  await region.getByRole("button", { name: `取消固定 ${name}` }).click();
  await expect(region.getByRole("option")).toHaveCount(0);
  await expect(region.getByText("尚无固定的项目")).toBeVisible();
  await expect(nav.getByRole("button", { name: "已固定", exact: true })).toHaveCount(1);
});
