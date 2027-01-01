import { expect, test, type Page } from "@playwright/test";

/**
 * BRW-B16: opening a folder inside 最近添加 / 已加星标 stays on the facet tab.
 * The preview seeds a child-bearing folder with an old modifiedAt into each facet
 * (?facetDrill=1); 文件夹优先 is switched off so it sorts low and the facet must scroll.
 */
const CASES = [
  { facet: "最近添加", folder: "夏日精选", child: /精选原片A/ },
  { facet: "已加星标", folder: "星标相册", child: /相册说明/ },
] as const;

async function signIn(page: Page) {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("/?scenario=m7a&facetDrill=1&chrome=hidden&delayMs=0");
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
}

for (const c of CASES) {
  test(`BRW-B16 ${c.facet}: opening a folder stays in the facet; back restores the list and its scroll`, async ({ page }) => {
    await signIn(page);
    const nav = page.getByRole("navigation", { name: "主导航" });
    const facetBtn = nav.getByRole("button", { name: c.facet, exact: true });
    const scroll = page.getByTestId("content-scroll");
    const list = page.getByRole("listbox", { name: "文件与文件夹列表" });
    const crumbs = page.getByRole("navigation", { name: "目录路径" });

    await facetBtn.click();
    await expect(page.getByRole("heading", { name: c.facet, exact: true })).toBeVisible();
    // Sort the folder low: switch 文件夹优先 off (per-facet display mode, other views untouched).
    await page.getByRole("button", { name: "排序" }).click();
    await page.getByRole("menuitemcheckbox", { name: "文件夹优先" }).click();
    // The status still reads "exhausted" from before the sort until the re-sorted reload starts,
    // so read the size only from an exhausted state, polling until the reload has settled.
    const exhaustedSize = async () => (await page.locator("[data-pagination-status]").getAttribute("data-pagination-status")) === "exhausted"
      ? Number(await list.getByRole("option").first().getAttribute("aria-setsize")) : 0;
    // Sorting never changes the total, so the size the poll settled on is the list size.
    let listSize = 0;
    await expect.poll(async () => (listSize = await exhaustedSize()), { timeout: 10_000 }).toBeGreaterThan(20);

    // 1. scroll the facet list a bit, in steps: the virtualised window mounts the deep row
    // only once it is near the viewport. Every step is a real scroll, tracked by the snapshot.
    const folder = list.getByRole("option", { name: new RegExp(c.folder) });
    await expect.poll(async () => {
      if (await folder.count()) {
        const visible = await folder.evaluate((el) => {
          const area = el.closest<HTMLElement>(".mp-content-scroll")!;
          const row = el.getBoundingClientRect();
          const box = area.getBoundingClientRect();
          // "Fully visible" honours the scroll-padding (floating-ball clearance, bd9a0e07):
          // a row inside it would be nudged by the double-click's scrollIntoView.
          const style = getComputedStyle(area);
          const padTop = Number.parseFloat(style.scrollPaddingTop) || 0;
          const padBottom = Number.parseFloat(style.scrollPaddingBottom) || 0;
          return row.top >= box.top + padTop && row.bottom <= box.bottom - padBottom ? 1 : 0;
        });
        if (visible) return 1;
      }
      await scroll.evaluate((node) => { node.scrollTop += 280; node.dispatchEvent(new Event("scroll")); });
      return 0;
    }, { timeout: 15_000, intervals: [120] }).toBe(1);
    const topBefore = await scroll.evaluate((node) => node.scrollTop);
    expect(topBefore).toBeGreaterThan(150);

    // 2. open the folder (fully visible: the double-click performs no further scroll)
    await folder.dblclick();

    // 3. still the facet: sidebar highlight, facet-root crumb first, children listed as a folder
    await expect(page.getByRole("heading", { name: c.folder, exact: true }).first()).toBeVisible();
    await expect(facetBtn).toHaveAttribute("aria-current", "page");
    await expect(crumbs.getByRole("button", { name: c.facet, exact: true })).toBeVisible();
    await expect(crumbs.getByRole("button", { name: "全部文件" })).toHaveCount(0);
    await expect(list.getByRole("option", { name: c.child })).toBeVisible();
    // The folder is not its own child: the rows switched to the folder listing.
    await expect(list.getByRole("option", { name: new RegExp(c.folder) })).toHaveCount(0);
    const drillSize = Number(await list.getByRole("option").first().getAttribute("aria-setsize"));
    expect(drillSize).toBeLessThan(listSize);

    // 4. the title-row back button
    await page.getByRole("button", { name: "返回上一级" }).click();

    // 5. the facet list is back with its B15 snapshot rows and scroll (within 2 px)
    await expect(page.getByRole("heading", { name: c.facet, exact: true })).toBeVisible();
    await expect(folder).toBeVisible();
    await expect.poll(() => scroll.evaluate((node) => node.scrollTop), { timeout: 3_000 })
      .toBeGreaterThanOrEqual(topBefore - 2);
    expect(await scroll.evaluate((node) => node.scrollTop)).toBeLessThanOrEqual(topBefore + 2);
  });
}


{
  const c = CASES[0];
  test(`BRW-B16 ${c.facet}: back restores the list and scroll under CPU throttling`, async ({ page }) => {
    await signIn(page);
    const nav = page.getByRole("navigation", { name: "主导航" });
    const facetBtn = nav.getByRole("button", { name: c.facet, exact: true });
    const scroll = page.getByTestId("content-scroll");
    const list = page.getByRole("listbox", { name: "文件与文件夹列表" });
    const crumbs = page.getByRole("navigation", { name: "目录路径" });

    await facetBtn.click();
    await expect(page.getByRole("heading", { name: c.facet, exact: true })).toBeVisible();
    // Sort the folder low: switch 文件夹优先 off (per-facet display mode, other views untouched).
    await page.getByRole("button", { name: "排序" }).click();
    await page.getByRole("menuitemcheckbox", { name: "文件夹优先" }).click();
    // The status still reads "exhausted" from before the sort until the re-sorted reload starts,
    // so read the size only from an exhausted state, polling until the reload has settled.
    const exhaustedSize = async () => (await page.locator("[data-pagination-status]").getAttribute("data-pagination-status")) === "exhausted"
      ? Number(await list.getByRole("option").first().getAttribute("aria-setsize")) : 0;
    // Sorting never changes the total, so the size the poll settled on is the list size.
    let listSize = 0;
    await expect.poll(async () => (listSize = await exhaustedSize()), { timeout: 10_000 }).toBeGreaterThan(20);

    // 1. scroll the facet list a bit, in steps: the virtualised window mounts the deep row
    // only once it is near the viewport. Every step is a real scroll, tracked by the snapshot.
    const folder = list.getByRole("option", { name: new RegExp(c.folder) });
    await expect.poll(async () => {
      if (await folder.count()) {
        const visible = await folder.evaluate((el) => {
          const area = el.closest<HTMLElement>(".mp-content-scroll")!;
          const row = el.getBoundingClientRect();
          const box = area.getBoundingClientRect();
          // "Fully visible" honours the scroll-padding (floating-ball clearance, bd9a0e07):
          // a row inside it would be nudged by the double-click's scrollIntoView.
          const style = getComputedStyle(area);
          const padTop = Number.parseFloat(style.scrollPaddingTop) || 0;
          const padBottom = Number.parseFloat(style.scrollPaddingBottom) || 0;
          return row.top >= box.top + padTop && row.bottom <= box.bottom - padBottom ? 1 : 0;
        });
        if (visible) return 1;
      }
      await scroll.evaluate((node) => { node.scrollTop += 280; node.dispatchEvent(new Event("scroll")); });
      return 0;
    }, { timeout: 15_000, intervals: [120] }).toBe(1);
    const topBefore = await scroll.evaluate((node) => node.scrollTop);
    expect(topBefore).toBeGreaterThan(150);

    // 2. open the folder (fully visible: the double-click performs no further scroll)
    await folder.dblclick();

    // 3. still the facet: sidebar highlight, facet-root crumb first, children listed as a folder
    await expect(page.getByRole("heading", { name: c.folder, exact: true }).first()).toBeVisible();
    await expect(facetBtn).toHaveAttribute("aria-current", "page");
    await expect(crumbs.getByRole("button", { name: c.facet, exact: true })).toBeVisible();
    await expect(crumbs.getByRole("button", { name: "全部文件" })).toHaveCount(0);
    await expect(list.getByRole("option", { name: c.child })).toBeVisible();
    // The folder is not its own child: the rows switched to the folder listing.
    await expect(list.getByRole("option", { name: new RegExp(c.folder) })).toHaveCount(0);
    const drillSize = Number(await list.getByRole("option").first().getAttribute("aria-setsize"));
    expect(drillSize).toBeLessThan(listSize);

    // 4. the title-row back button
    const cdp = await page.context().newCDPSession(page);
    await cdp.send("Emulation.setCPUThrottlingRate", { rate: 6 });
    await page.getByRole("button", { name: "返回上一级" }).click();

    // 5. the facet list is back with its B15 snapshot rows and scroll (within 2 px)
    await expect(page.getByRole("heading", { name: c.facet, exact: true })).toBeVisible();
    await expect(folder).toBeVisible();
    await expect.poll(() => scroll.evaluate((node) => node.scrollTop), { timeout: 3_000 })
      .toBeGreaterThanOrEqual(topBefore - 2);
    expect(await scroll.evaluate((node) => node.scrollTop)).toBeLessThanOrEqual(topBefore + 2);
  });
}
