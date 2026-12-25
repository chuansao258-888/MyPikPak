import { expect, type Locator, type Page } from "@playwright/test";

/** UI-11: every SelectionActionBar/ActionTray portals into `.mp-shell`; kept-alive pages keep
 *  their closed bar there too, so a page-scoped selector misses it and a bare `.mp-shell`
 *  selector matches several. The open bar is the single one with data-open="true". */
export async function expectSingleOpenBar(page: Page, className = "mp-selection-bar"): Promise<Locator> {
  const open = page.locator(`.mp-shell > .${className}[data-open="true"]`);
  await expect(open, `exactly one open .${className} in .mp-shell`).toHaveCount(1);
  await expect(open).toBeVisible();
  return open;
}

export function openBar(page: Page, className = "mp-selection-bar"): Locator {
  return page.locator(`.mp-shell > .${className}[data-open="true"]`);
}
