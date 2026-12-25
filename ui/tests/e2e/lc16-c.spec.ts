// Live-check round 016, lane C: the panels of 片单 and the step buttons of the player and the image window.
import { expect, test, type Locator, type Page } from "@playwright/test";
import { shoot, WORKSPACE_PAGES } from "./helpers/lc15-pages";

const bottom = (target: Locator) => target.evaluate((node) => node.getBoundingClientRect().bottom);
const roundButtons = (page: Page) => page.locator(".mp-viewer-side-nav");
const barButton = (page: Page, name: string) =>
  page.locator(".mp-player-bottom-bar").getByRole("button", { name, exact: true });

async function openWindow(page: Page, width: number, scenario: string) {
  await page.setViewportSize({ width, height: width === 980 ? 720 : 900 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto(`/viewer.html?scenario=${scenario}`, { timeout: 15_000 });
}

for (const width of [1440, 980] as const) {
  test(`UI-68 the panels of 片单 end at the page and their last row scrolls clear of the ball at ${width}`, async ({ page }) => {
    await WORKSPACE_PAGES.find((entry) => entry.name === "collections")!.open(page, width);
    const end = await bottom(page.locator(".mp-library-page"));
    const content = page.locator(".mp-collections-content");
    expect(Math.abs(await bottom(page.locator(".mp-collections-sidebar")) - end)).toBeLessThanOrEqual(2);
    expect(Math.abs(await bottom(content) - end)).toBeLessThanOrEqual(2);
    await shoot(page, `lc16-c-lists-${width}.png`);

    // The tree lies over the cards in the narrow window.
    if (width === 980) await page.getByRole("button", { name: "收起片单树" }).click();
    await content.getByRole("button", { name: /^预览片单/ }).last().dblclick();
    const lastCard = content.locator(".mp-work-poster-card").last();
    await expect(lastCard).toBeVisible();
    expect(Math.abs(await bottom(content) - end)).toBeLessThanOrEqual(2);
    await shoot(page, `lc16-c-list-open-${width}.png`);

    // Two works fill no window, so a low one shows the end of the scrolled content.
    await page.setViewportSize({ width, height: 480 });
    await content.evaluate((node) => { node.scrollTop = node.scrollHeight; });
    expect(await content.evaluate((node) => node.scrollTop)).toBeGreaterThan(0);
    expect(await bottom(content) - await bottom(lastCard)).toBeGreaterThanOrEqual(83);
    await shoot(page, `lc16-c-list-end-${width}.png`);
  });

  test(`UI-69 one single item has no round buttons, and the buttons in the bar are off, at ${width}`, async ({ page }) => {
    await openWindow(page, width, "player-single");
    for (const name of ["上一项", "下一项"]) {
      await expect(barButton(page, name)).toBeDisabled();
      await expect(barButton(page, name)).toHaveCSS("opacity", "0.45");
    }
    await expect(roundButtons(page)).toHaveCount(0);
    await shoot(page, `lc16-c-player-single-${width}.png`);
    await barButton(page, "播放设置").click();
    await expect(page.getByRole("dialog", { name: "播放设置" })).toBeVisible();
    await expect(roundButtons(page)).toHaveCount(0);
    await shoot(page, `lc16-c-player-single-menu-${width}.png`);

    await openWindow(page, width, "viewer-single");
    await expect(page.getByText("1 / 1")).toBeVisible();
    await expect(roundButtons(page)).toHaveCount(0);
    await page.keyboard.press("ArrowRight");
    await expect(page.getByText("已是最后一项")).toBeVisible();
    await expect(page.getByRole("button", { name: "上一项", exact: true })).toHaveCount(0);
    await shoot(page, `lc16-c-image-single-${width}.png`);
  });

  test(`UI-69 the first and the last item turn the button of their direction off at ${width}`, async ({ page }) => {
    await openWindow(page, width, "player-landscape-playing");
    const [prev, next] = [page.locator(".mp-viewer-side-nav--prev"), page.locator(".mp-viewer-side-nav--next")];
    await expect(prev).toBeDisabled();
    await expect(prev.locator("svg")).toHaveCSS("opacity", "0.45");
    await expect(barButton(page, "上一项")).toBeDisabled();
    await expect(next).toBeEnabled();
    await expect(barButton(page, "下一项")).toBeEnabled();
    await shoot(page, `lc16-c-player-first-${width}.png`);

    for (let step = 1; step < 12; step += 1) await next.click();
    await expect(next).toBeDisabled();
    await expect(barButton(page, "下一项")).toBeDisabled();
    await expect(prev).toBeEnabled();
    await expect(barButton(page, "上一项")).toBeEnabled();
    await shoot(page, `lc16-c-player-last-${width}.png`);

    // The button turned off under the pointer; the controls still hide when the pointer has left it.
    await page.mouse.move(width / 2, 300);
    await expect(page.getByRole("main", { name: "视频播放器" })).toHaveClass(/mp-player-root--controls-hidden/);
  });
}
