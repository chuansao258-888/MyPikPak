import { expect, type Page } from "@playwright/test";

export async function openM4(page: Page, scenario = "m4-writes", extraQuery = "") {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto(`/?scenario=${scenario}&chrome=hidden&delayMs=0${extraQuery}`);
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("option").first()).toBeVisible();
}

export const trashNav = (page: Page) => page.getByRole("navigation").getByRole("button", { name: "回收站", exact: true });
