import { expect, test, type Page } from "@playwright/test";
import { applyAppearance, paintWallpaper } from "./helpers/appearance";
import { signInAt } from "./helpers/lc15-pages";

// LC-122: over a dark wallpaper the edge of the sidebar and of the toolbar is a faint line, not a white one.

/** How much lighter (0 to 255) the lightest pixel at an edge is than the lighter of its two sides. */
async function edgeStep(page: Page, at: { x: number; y: number }, across: "x" | "y") {
  const reach = 6;
  const clip = across === "x"
    ? { x: Math.round(at.x) - reach, y: Math.round(at.y), width: reach * 2, height: 1 }
    : { x: Math.round(at.x), y: Math.round(at.y) - reach, width: 1, height: reach * 2 };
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

for (const width of [1440, 980]) {
  test(`lc122 the frame has no white line over a dark wallpaper at ${width}`, async ({ page }, testInfo) => {
    await signInAt(page, width, "m7a");
    const own = (await page.locator(".mp-wallpaper-img").getAttribute("src"))!;
    const dark = await paintWallpaper(page, ["#3a2620", "#171514"], "rgba(0, 0, 0, 0)");
    const sidebar = (await page.locator(".mp-sidebar").boundingBox())!;
    const toolbar = (await page.locator(".mp-toolbar").boundingBox())!;
    for (const transparency of [50, 75, 100]) {
      await applyAppearance(page, dark, 95, transparency);
      const side = await edgeStep(page, { x: sidebar.x + sidebar.width, y: 520 }, "x");
      const top = await edgeStep(page, { x: toolbar.x + toolbar.width / 2, y: toolbar.y + toolbar.height }, "y");
      await page.screenshot({ path: testInfo.outputPath(`frame-${width}-dark-t${transparency}.png`), animations: "disabled" });
      expect(side, `sidebar, transparency=${transparency}`).toBeLessThanOrEqual(36);
      expect(top, `toolbar, transparency=${transparency}`).toBeLessThanOrEqual(36);
    }
    await applyAppearance(page, own, 95, 100);
    await page.screenshot({ path: testInfo.outputPath(`frame-${width}-own-t100.png`), animations: "disabled" });
  });
}
