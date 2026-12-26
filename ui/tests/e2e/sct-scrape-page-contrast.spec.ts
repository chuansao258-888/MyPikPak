// UI-R67: the text of the page 刮削 keeps >= 4.5:1 on every kind of wallpaper, bright and dim, on thick and on thin glass.
import { expect, test, type Page } from "@playwright/test";
import { applyAppearance, expectReadable, paintWallpaper } from "./helpers/appearance";
import { openScrapePage } from "./helpers/library";

const TEXT = [".mp-page-title", ".mp-task-name", ".mp-scrape-page-result", ".mp-transfer-scope button", ".mp-filter-chip"];
const STATES = {
  waiting: [...TEXT, ".mp-task-summary-head", ".mp-notice-card-text"],
  unfinished: [...TEXT, ".mp-notice-card-text"],
} as const;

async function walls(page: Page) {
  return {
    own: (await page.locator(".mp-wallpaper-img").getAttribute("src"))!,
    dark: await paintWallpaper(page, ["#6d4531", "#2c2a29"], "rgba(255, 255, 255, 0.35)"),
    light: await paintWallpaper(page, ["#f3e3d3", "#dfe9f2"], "rgba(90, 70, 50, 0.35)"),
  };
}

for (const width of [1440, 980]) {
  for (const [state, selectors] of Object.entries(STATES)) {
    test(`sct_9_text_of_${state}_is_readable_in_every_appearance_at_${width}`, async ({ page }, testInfo) => {
      test.setTimeout(150_000);
      await page.setViewportSize({ width, height: width === 980 ? 720 : 900 });
      await page.emulateMedia({ reducedMotion: "reduce" });
      await page.goto(`/?scenario=library&scrape=${state}&chrome=hidden&delayMs=0`);
      await page.getByRole("button", { name: "使用 Google 登录" }).click();
      const scrape = await openScrapePage(page);
      await expect(scrape.getByRole("option").first()).toBeVisible();
      const unreadable: string[] = [];
      for (const [name, src] of Object.entries(await walls(page))) {
        for (const [brightness, transparency] of [[100, 0], [100, 50], [100, 100], [60, 100]] as const) {
          await applyAppearance(page, src, brightness, transparency);
          const where = `${name}-b${brightness}-t${transparency}`;
          await expectReadable(page, [...selectors], where).catch((error: Error) => unreadable.push(`${where}: ${error.message.split("\n")[0]}`));
          if (transparency === 100) await page.screenshot({ path: testInfo.outputPath(`${where}.png`) });
        }
      }
      expect(unreadable).toEqual([]);
    });
  }
}
