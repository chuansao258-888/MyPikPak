import { expect, type Locator, type Page } from "@playwright/test";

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

/** SCT-3: 传输 at its segment 刮削; answers the page. */
export async function openScrapePage(page: Page): Promise<Locator> {
  await page.getByRole("navigation", { name: "主导航" }).getByRole("button", { name: /^传输/ }).click();
  // The loading page has the control too; what is pressed there is gone with it.
  await expect(page.locator("[data-page-shell]")).toHaveCount(0);
  await page.locator(".mp-transfer-scope:visible").getByRole("button", { name: "刮削", exact: true }).click();
  await expect(page.locator("[data-page-shell]")).toHaveCount(0);
  const scrape = page.locator(".mp-scrape-page");
  await expect(scrape).toBeVisible();
  return scrape;
}

export async function backToLibrary(page: Page): Promise<void> {
  await page.getByRole("navigation", { name: "主导航" }).getByRole("button", { name: /^影库/ }).click();
}

/** LC-146: confirms the batch scrape options dialog with optional checkbox toggles. */
export async function confirmScrapeOptions(
  page: Page,
  options?: { overwrite?: boolean; withSubtitles?: boolean; auto?: boolean },
): Promise<void> {
  const dialog = page.getByRole("dialog", { name: /^刮削 \d+ 部作品$/ });
  await expect(dialog).toBeVisible();
  if (options?.overwrite !== undefined) {
    const box = dialog.getByRole("checkbox", { name: /覆盖已有封面/ });
    if ((await box.isChecked()) !== options.overwrite) await box.click();
  }
  if (options?.withSubtitles !== undefined) {
    const box = dialog.getByRole("checkbox", { name: /同时下载字幕/ });
    if ((await box.isChecked()) !== options.withSubtitles) await box.click();
  }
  if (options?.auto !== undefined) {
    const box = dialog.getByRole("checkbox", { name: /查到后自动写入云盘/ });
    if ((await box.isChecked()) !== options.auto) await box.click();
  }
  await dialog.getByRole("button", { name: "开始刮削", exact: true }).click();
  await expect(dialog).toHaveCount(0);
}

/** SCT-7: looks up the first `count` unscraped works, one after the other, each in its own small panel; the last panel stays open. */
export async function lookUpOneByOne(page: Page, count: number): Promise<Locator> {
  const panel = page.getByRole("complementary", { name: "刮削预览" });
  await page.getByRole("button", { name: /^未刮削/ }).click();
  const posters = page.locator(".mp-work-poster-wall button.mp-work-poster");
  await expect(posters).toHaveCount(6);
  for (let index = 0; index < count; index += 1) {
    if (index > 0) await panel.locator("header").getByRole("button", { name: "关闭", exact: true }).click();
    await expect(panel).toHaveCount(0);
    // The ball and the selection bar lie over the lower part of the wall.
    await posters.nth(index).click({ position: { x: 8, y: 8 } });
    await page.locator('.mp-selection-bar[data-open="true"]').getByRole("button", { name: "刮削", exact: true }).click();
    await expect(panel.locator("header [role=status]")).toHaveText("1 / 1");
  }
  return panel;
}
