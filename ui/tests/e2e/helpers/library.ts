import type { Locator, Page } from "@playwright/test";

/** LIB2-6: non-compact windows carry 导入影库文件夹… in the shell toolbar; a compact
 *  window keeps it in the library header ··· menu. (L15 renamed 导入… so it is no
 *  longer shared with the collection import.) */
export async function openLibraryImport(page: Page, width: number): Promise<void> {
  if (width <= 1120) {
    await page.getByRole("button", { name: "管理影库文件夹", exact: true }).click();
    await page.getByRole("menuitem", { name: "导入影库文件夹…", exact: true }).click();
    return;
  }
  await page.getByRole("button", { name: "导入影库文件夹…", exact: true }).click();
}

/** Open the hosted 片单 tree drawer below the 1024 px breakpoint. */
export async function showCollectionTreeIfNeeded(page: Page, width: number): Promise<void> {
  if (width > 1024) return;
  const show = page.getByRole("button", { name: "显示片单树（Ctrl+Shift+B）" });
  await show.waitFor({ state: "visible" });
  await show.click();
}

/** The list of 刮削预览 renders the rows on screen and those next to it: goes down it until `found` answers true. */
async function walkScrapeList(panel: Locator, found: () => Promise<boolean>) {
  const list = panel.locator(".mp-scrape-scroll");
  await list.evaluate((node) => { node.scrollTop = 0; });
  for (;;) {
    await panel.page().waitForTimeout(100);
    if (await found()) return;
    const moved = await list.evaluate((node) => {
      const before = node.scrollTop;
      node.scrollTop += Math.max(40, node.clientHeight - 40);
      return node.scrollTop > before;
    });
    if (!moved) return;
  }
}

export async function revealInScrapeList(panel: Locator, target: Locator) {
  await walkScrapeList(panel, async () => await target.count() > 0);
  await target.first().scrollIntoViewIfNeeded();
}

export async function scrapeListTitles(panel: Locator) {
  const titles = new Set<string>();
  await walkScrapeList(panel, async () => {
    for (const title of await panel.locator(".mp-scrape-row :is(.mp-scrape-title, .mp-checkbox-label)").allTextContents()) titles.add(title);
    return false;
  });
  return [...titles];
}
