// SCT-9: the control of 传输 stands at the same place in every segment, and the title row holds it on one line.
import { expect, test, type Page } from "@playwright/test";

const SEGMENTS = ["PC 下载", "本地上传", "云下载"];

async function openTransfers(page: Page, width: number) {
  await page.setViewportSize({ width, height: width === 980 ? 720 : 900 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("/?scenario=m5b&chrome=hidden&delayMs=0");
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await page.getByRole("navigation").getByRole("button", { name: "传输", exact: true }).click();
  await expect(page.getByRole("heading", { name: "传输", exact: true })).toBeVisible();
  // The page that is still loading has the control too; what is pressed there is gone with it.
  await expect(page.locator("[data-page-shell]")).toHaveCount(0);
}

for (const width of [1440, 980]) {
  test(`sct_9_control_keeps_its_place_and_the_focus_at_${width}`, async ({ page }) => {
    await openTransfers(page, width);
    const row = page.locator(".mp-content-title-row:visible");
    const control = row.locator(".mp-transfer-scope");
    const lefts: number[] = [];
    for (const name of SEGMENTS) {
      const segment = control.getByRole("button", { name, exact: true });
      await segment.click();
      // The control moves from the loading page into the real one.
      await expect(page.locator("[data-page-shell]")).toHaveCount(0);
      await expect(segment).toHaveAttribute("aria-pressed", "true");
      await expect(segment).toBeFocused();
      const [box, rowBox, title] = await Promise.all([
        control.boundingBox(), row.boundingBox(), row.locator(".mp-page-title").boundingBox(),
      ]);
      lefts.push(box!.x);
      expect(box!.height).toBeLessThanOrEqual(37);
      expect(box!.x).toBeGreaterThanOrEqual(title!.x + title!.width);
      expect(await row.evaluate((node) => node.scrollWidth - node.clientWidth)).toBeLessThanOrEqual(1);
      const right = await row.evaluate((node) => Math.max(...[...node.querySelectorAll("button")]
        .filter((button) => button.offsetParent !== null).map((button) => button.getBoundingClientRect().right)));
      const padding = await row.evaluate((node) => Number.parseFloat(getComputedStyle(node).paddingRight) || 0);
      expect(Math.abs(rowBox!.x + rowBox!.width - padding - right)).toBeLessThanOrEqual(1);
    }
    for (const left of lefts) expect(Math.abs(left - lefts[0]!)).toBeLessThanOrEqual(1);
  });
}
