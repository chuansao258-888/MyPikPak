import { expect, type Locator, type Page } from "@playwright/test";

/**
 * UI-R73a e2e centring assertion: an opened dialog panel must sit at the viewport's
 * horizontal centre within 1 px. Polled so the shared Dialog open animation (origin
 * scale/translate, M-02) has settled before the geometry is judged.
 */
export async function expectDialogCentred(page: Page, dialog: Locator): Promise<void> {
  const viewport = page.viewportSize();
  expect(viewport, "expectDialogCentred requires page.setViewportSize to have been called").not.toBeNull();
  const centreX = viewport!.width / 2;
  await expect
    .poll(
      async () => {
        const box = await dialog.first().boundingBox();
        return box === null ? Number.POSITIVE_INFINITY : Math.abs(box.x + box.width / 2 - centreX);
      },
      { message: `dialog panel centre must be within 1 px of viewport centre x=${centreX}` },
    )
    .toBeLessThanOrEqual(1);
}
