import type { Page } from "@playwright/test";

/** UI-58: the path folds only when it does not fit, so a test of the folded path makes the row narrow. */
export async function narrowBreadcrumbRow(page: Page) {
  await page.addStyleTag({ content: ".mp-breadcrumb-row { max-width: 180px; }" });
}
