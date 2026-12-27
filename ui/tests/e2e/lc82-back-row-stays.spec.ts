// LC-82 (user 2026-12-27 「这个滚动的时候不固定，导致滚下去了必须再滑上来才能回上一级」): on every page with a way back,
// the back button and the path stay where they are while the content scrolls.
import { expect, test, type Page } from "@playwright/test";
import { openM6, sharesNav } from "./m6-helpers";
import { importDemoWorks, openNav, shoot, signInAt } from "./helpers/lc15-pages";

const librarySegment = (page: Page, name: string) =>
  page.locator(".mp-library-sticky .mp-segmented").getByRole("button", { name, exact: true }).click();

async function openLibrary(page: Page, width: number) {
  await signInAt(page, width, "library");
  await openNav(page, "影库");
  await importDemoWorks(page, width);
}

async function openCollection(page: Page, width: number) {
  await signInAt(page, width, "col3-cinema", "&driveTest=1");
  await openNav(page, "影库");
  await page.getByRole("button", { name: "片单", exact: true }).click();
  await page.locator(".mp-cinema-stage").getByRole("button", { name: /^私人影库 .*部作品/ }).dblclick();
  await expect(page.locator(".mp-cinema-stage .mp-work-poster-card").first()).toBeVisible();
}

const PAGES: readonly { name: string; open: (page: Page, width: number) => Promise<void> }[] = [
  { name: "files-folder", open: async (page, width) => {
    await signInAt(page, width, "duplicates");
    await page.getByRole("option", { name: /旅行照片/ }).first().dblclick();
    await expect(page.locator(".mp-files-back-btn:visible")).toBeVisible();
  } },
  { name: "duplicates", open: async (page, width) => {
    await signInAt(page, width, "duplicates");
    await page.getByRole("option", { name: /旅行照片/ }).click({ button: "right" });
    await page.getByRole("menuitem", { name: "在此文件夹中查重" }).click();
    await expect(page.getByRole("heading", { name: "重复文件" })).toBeVisible();
  } },
  { name: "library-actor", open: async (page, width) => {
    await openLibrary(page, width);
    await librarySegment(page, "演员");
    await page.locator(".mp-lib-actor:visible").first().dblclick();
    await expect(page.locator(".mp-lib-entity-header:visible")).toBeVisible();
  } },
  { name: "library-series", open: async (page, width) => {
    await openLibrary(page, width);
    await librarySegment(page, "系列");
    await page.locator(".mp-lib-entity-card:visible").first().dblclick();
    await expect(page.locator(".mp-lib-entity-header:visible")).toBeVisible();
  } },
  { name: "share", open: async (page, width) => {
    await openM6(page);
    await page.setViewportSize({ width, height: width === 980 ? 720 : 900 });
    await sharesNav(page).click();
    await page.getByRole("table", { name: "分享列表" }).getByRole("row").filter({ hasText: "海边日记.mp4" }).dblclick();
    await page.getByRole("dialog", { name: "分享详情" }).getByRole("button", { name: "查看分享文件" }).click();
    await expect(page.getByText("行程计划.pdf")).toBeVisible();
  } },
  { name: "library-tag", open: async (page, width) => {
    await openLibrary(page, width);
    await librarySegment(page, "标签");
    await page.locator(".mp-lib-tag-row:visible").first().dblclick();
    await expect(page.locator(".mp-lib-entity-header:visible")).toBeVisible();
  } },
  { name: "library-work", open: async (page, width) => {
    await openLibrary(page, width);
    await page.locator(".mp-work-poster-wall button.mp-work-poster").first().dblclick({ position: { x: 8, y: 8 } });
    await expect(page.locator(".mp-library-page .mp-work-page")).toBeVisible();
  } },
  { name: "collection", open: openCollection },
  { name: "collection-folder", open: async (page, width) => {
    await openCollection(page, width);
    await page.getByLabel("在片单中筛选").fill("普通资料夹");
    await page.locator(".mp-work-poster-title").getByText("普通资料夹", { exact: true }).dblclick();
    await expect(page.getByRole("heading", { name: "普通资料夹" })).toBeVisible();
  } },
  { name: "collection-work", open: async (page, width) => {
    await openCollection(page, width);
    await page.getByLabel("在片单中筛选").fill("电影作品 02");
    await page.locator(".mp-cinema-stage .mp-work-poster-title").getByText("电影作品 02", { exact: true }).dblclick();
    await expect(page.locator(".mp-cinema-stage .mp-work-page")).toBeVisible();
  } },
];

for (const width of [1440, 980]) {
  for (const { name, open } of PAGES) {
    test(`lc82_the_way_back_stays_on_${name.replace("-", "_")}_at_${width}`, async ({ page }) => {
      await open(page, width);
      const back = page.locator(".mp-back-btn:visible").first();
      await expect(back).toBeVisible();
      await page.waitForTimeout(400);
      const before = (await back.boundingBox())!;
      await shoot(page, `lc82-${name}-${width}-top.png`);
      // Every scroller of the page gets more content than fits, so that the test does not hang on the demo data.
      const moved = await page.evaluate(() => {
        const all = [...document.querySelectorAll<HTMLElement>(".mp-main-col, .mp-main-col *")].filter((element) =>
          /auto|scroll/.test(getComputedStyle(element).overflowY) && element.clientHeight > 200 && element.clientWidth > 400);
        // The content stands in the innermost one; those around it have nothing to scroll.
        const scrollers = all.filter((element) => !all.some((other) => other !== element && element.contains(other)));
        for (const scroller of scrollers) {
          const more = document.createElement("div");
          more.style.cssText = "flex: none; height: 3000px";
          scroller.append(more);
          scroller.scrollTop = 260;
        }
        return scrollers.filter((scroller) => scroller.scrollTop > 200).map((scroller) => scroller.className);
      });
      expect(moved, "something scrolls").not.toEqual([]);
      await page.waitForTimeout(100);
      await shoot(page, `lc82-${name}-${width}.png`);
      expect(await back.boundingBox(), `the back button moved with ${moved.join(" | ")}`).toEqual(before);
      await back.click();
    });
  }
}

test("lc82_the_page_keys_move_an_opened_list", async ({ page }) => {
  await openCollection(page, 980);
  const list = page.locator(".mp-collections-scroll");
  await list.evaluate((node) => { const more = document.createElement("div"); more.style.height = "3000px"; node.append(more); });
  await expect(list).toBeFocused();
  // The list comes to rest before the next key: Chromium can drop a key in the last 40 ms of its own smooth scroll.
  await list.evaluate((node) => node.addEventListener("scrollend", () => node.setAttribute("data-rested", "true"), { once: true }));
  await page.keyboard.press("PageDown");
  await expect(list).toHaveAttribute("data-rested", "true");
  expect(await list.evaluate((node) => node.scrollTop)).toBeGreaterThan(100);
  await page.keyboard.press("Home");
  await expect.poll(() => list.evaluate((node) => node.scrollTop)).toBe(0);
});
