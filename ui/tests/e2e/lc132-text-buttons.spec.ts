import { expect, test, type Locator, type Page } from "@playwright/test";
import { applyAppearance, expectReadable, paintWallpaper } from "./helpers/appearance";
import { signInAt } from "./helpers/lc15-pages";
import { openScrapePage } from "./helpers/library";

// LC-132: a text button on a card, in a list or in a dialog is blue and readable at every transparency.
async function staysBlue(page: Page, button: Locator, selector: string, name: string, shot: (file: string) => string) {
  const walls = {
    own: (await page.locator(".mp-wallpaper-img").getAttribute("src"))!,
    light: await paintWallpaper(page, ["#f3e3d3", "#dfe9f2"], "rgba(90, 70, 50, 0.35)"),
    dark: await paintWallpaper(page, ["#6d4531", "#2c2a29"], "rgba(255, 255, 255, 0.35)"),
  };
  for (const [wall, src] of Object.entries(walls)) {
    for (const transparency of [50, 100]) {
      const where = `${name} ${wall} transparency=${transparency}`;
      await applyAppearance(page, src, 95, transparency);
      const [red, , blue] = await button.evaluate((node) => {
        const colour = getComputedStyle(node).color;
        // A mixed colour is given in parts of one: color(srgb 0 0.2 0.4).
        return colour.match(/[\d.]+/g)!.map((part) => Number(part) * (colour.startsWith("color(") ? 255 : 1));
      });
      expect.soft(blue! - red!, `${where}: the button is blue`).toBeGreaterThan(70);
      await page.screenshot({ path: shot(`${name}-${wall}-t${transparency}.png`), animations: "disabled" });
      await expectReadable(page, [selector], where);
    }
  }
}

for (const width of [1440, 980]) {
  test(`lc132 the ball panel at ${width}`, async ({ page }, info) => {
    await signInAt(page, width, "m5b");
    await page.getByRole("button", { name: "云下载，2 个活动任务", exact: true }).hover();
    const button = page.locator(".mp-bubble-panel").getByRole("button", { name: "完整传输" });
    await expect(button).toBeVisible();
    await button.focus();
    await staysBlue(page, button, ".mp-bubble-panel .mp-btn--ghost", `ball-${width}`, (file) => info.outputPath(file));
  });

  test(`lc132 the suggested name at ${width}`, async ({ page }, info) => {
    await signInAt(page, width, "m7a");
    await page.getByRole("button", { name: "新建文件夹", exact: true }).click();
    const dialog = page.getByRole("dialog", { name: "新建文件夹" });
    await dialog.getByRole("textbox").fill("旅行照片");
    const button = dialog.getByRole("button", { name: /改用建议名称/ });
    await expect(button).toBeVisible();
    await page.mouse.move(2, 2);
    await staysBlue(page, button, "[role=dialog] .mp-btn--ghost", `name-${width}`, (file) => info.outputPath(file));
  });

  test(`lc132 the list 刮削 at ${width}`, async ({ page }, info) => {
    await signInAt(page, width, "library", "&scrape=unfinished");
    const scrape = await openScrapePage(page);
    const button = scrape.getByRole("option").first().getByRole("button", { name: "重试" });
    await expect(button).toBeVisible();
    await page.mouse.move(2, 2);
    await staysBlue(page, button, ".mp-scrape-page .mp-btn--ghost", `scrape-${width}`, (file) => info.outputPath(file));
  });
}
