import { expect, test, type Page } from "@playwright/test";
import { applyAppearance, paintWallpaper } from "./helpers/appearance";
import { signInAt } from "./helpers/lc15-pages";
import { openScrapePage } from "./helpers/library";

// LC-133: no hard white line around glass over a dark wallpaper, at any transparency.

/** How much lighter (0 to 255) the lightest pixel at the top edge is than the lighter of its two sides. */
async function topEdgeStep(page: Page, selector: string) {
  const box = (await page.locator(selector).first().boundingBox())!;
  const reach = 5;
  const clip = { x: Math.round(box.x + box.width / 2), y: Math.round(box.y) - reach, width: 1, height: reach * 2 + 2 };
  const picture = (await page.screenshot({ clip, animations: "disabled" })).toString("base64");
  return page.evaluate(async (data) => {
    const image = new Image();
    image.src = `data:image/png;base64,${data}`;
    await image.decode();
    const canvas = document.createElement("canvas");
    canvas.width = image.width;
    canvas.height = image.height;
    const context = canvas.getContext("2d")!;
    context.drawImage(image, 0, 0);
    const bytes = context.getImageData(0, 0, image.width, image.height).data;
    const grey = Array.from({ length: bytes.length / 4 }, (_, i) => (bytes[i * 4]! + bytes[i * 4 + 1]! + bytes[i * 4 + 2]!) / 3);
    return Math.max(...grey) - Math.max(grey[0]!, grey[grey.length - 1]!);
  }, picture);
}

async function checkEdges(page: Page, name: string, selectors: string[], shot: (file: string) => string) {
  const own = (await page.locator(".mp-wallpaper-img").getAttribute("src"))!;
  const dark = await paintWallpaper(page, ["#3a2620", "#171514"], "rgba(0, 0, 0, 0)");
  for (const [wall, src] of [["dark", dark], ["own", own]] as const) {
    for (const transparency of [50, 100]) {
      await applyAppearance(page, src, 95, transparency);
      await page.screenshot({ path: shot(`${name}-${wall}-t${transparency}.png`), animations: "disabled" });
      if (wall === "own") continue;
      for (const selector of selectors) {
        expect.soft(await topEdgeStep(page, selector), `${selector}, transparency=${transparency}`).toBeLessThanOrEqual(36);
      }
    }
  }
}

for (const width of [1440, 980]) {
  test(`lc133 page edges stay soft over a dark wallpaper at ${width}`, async ({ page }, testInfo) => {
    await signInAt(page, width, "m7a");
    await checkEdges(page, `files-${width}`, [".mp-view-toggle"], (file) => testInfo.outputPath(file));
  });
  test(`lc133 dialog edges stay soft over a dark wallpaper at ${width}`, async ({ page }, testInfo) => {
    await signInAt(page, width, "m7a");
    await page.getByRole("button", { name: "新建文件夹", exact: true }).click();
    await expect(page.locator(".mp-dialog-panel")).toBeVisible();
    await checkEdges(page, `dialog-${width}`, [".mp-dialog-panel"], (file) => testInfo.outputPath(file));
  });
  test(`lc133 notice edges stay soft over a dark wallpaper at ${width}`, async ({ page }, testInfo) => {
    await signInAt(page, width, "library", "&scrape=unfinished");
    await openScrapePage(page);
    await expect(page.locator(".mp-notice-card").first()).toBeVisible();
    await checkEdges(page, `scrape-${width}`, [".mp-notice-card"], (file) => testInfo.outputPath(file));
  });
}
