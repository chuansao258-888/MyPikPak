import type { Page } from "@playwright/test";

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
