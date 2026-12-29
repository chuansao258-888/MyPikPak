import { expect, test, type Page } from "@playwright/test";

/**
 * LC-111 (hard gate): a scroller gets a mask as soon as it has moved, and Chromium blurs nothing
 * behind a glass inside a masked element. A frosted part of a scrolling page would therefore turn
 * clear with the first pixel. Lists every visible one.
 */
async function glassThatLosesItsBlur(page: Page): Promise<string[]> {
  return page.evaluate(() => {
    for (const scroller of document.querySelectorAll(".mp-content-scroll, .mp-library-panel, .mp-collections-scroll")) {
      scroller.setAttribute("data-scrolled", "true");
    }
    const found = new Set<string>();
    for (const element of document.querySelectorAll("body *")) {
      if (getComputedStyle(element).backdropFilter === "none" || element.getClientRects().length === 0) continue;
      for (let parent = element.parentElement; parent; parent = parent.parentElement) {
        if (getComputedStyle(parent).maskImage === "none") continue;
        found.add(`${element.className} in ${parent.className}`);
        break;
      }
    }
    return [...found];
  });
}

async function login(page: Page, scenario: string): Promise<void> {
  await page.goto(`/?scenario=${scenario}`);
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
}

test("LC-111: the pages of the sidebar have no glass under the mask of their scroller", async ({ page }) => {
  await login(page, "m5-collections");
  expect(await glassThatLosesItsBlur(page), "全部文件").toEqual([]);
  await page.locator(".mp-sidebar").getByText("影库", { exact: true }).click();
  for (const tab of ["作品", "片单"]) {
    await page.getByRole("tab", { name: tab }).or(page.getByRole("button", { name: tab, exact: true })).first().click();
    await expect(page.locator(".mp-library-panel")).toBeVisible();
    expect(await glassThatLosesItsBlur(page), tab).toEqual([]);
  }
  await page.locator(".mp-sidebar").getByText("传输", { exact: true }).click();
  await expect(page.getByRole("heading", { name: "传输", exact: true })).toBeVisible();
  expect(await glassThatLosesItsBlur(page), "传输").toEqual([]);
});

test("LC-111: the groups of 重复文件 look the same before and after scrolling", async ({ page }) => {
  await login(page, "duplicates");
  await page.getByRole("option", { name: /旅行照片/ }).click({ button: "right" });
  await page.getByRole("menuitem", { name: "在此文件夹中查重" }).click();
  await page.locator(".mp-duplicates-page").getByRole("button", { name: "全部文件", exact: true }).click();
  await expect(page.locator(".mp-duplicate-card").first()).toBeVisible();
  expect(await glassThatLosesItsBlur(page)).toEqual([]);
});
