import { expect, test, type Page } from "@playwright/test";
import path from "node:path";

const SHOT_DIR = path.resolve(import.meta.dirname, "../../dist/playwright/brw-b18");

// openM4 forces reduced motion; BRW-B18 needs both animated and reduced runs, so this helper
// mirrors it but leaves the motion preference to the caller.
async function openScenario(page: Page, width: number, reducedMotion: boolean) {
  await page.setViewportSize({ width, height: width === 980 ? 720 : 900 });
  await page.emulateMedia({ reducedMotion: reducedMotion ? "reduce" : "no-preference" });
  await page.goto("/?scenario=m4-writes&chrome=hidden&delayMs=0&restoreRows=20");
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("option").first()).toBeVisible();
}

// The folder opens in its own display mode; switch view inside it. 20 children at 8/page → DRV-R1
// auto-loads all three pages. The loaded count is read from aria-setsize so it survives the
// virtual window, letting us assert the pages without touching the DOM tail.
async function openDemoFolder(page: Page, view: "list" | "grid") {
  await page.getByRole("option", { name: /撤销演示夹/ }).dblclick();
  await expect(page.getByRole("option", { name: /还原文件/ }).first()).toBeVisible();
  await page.getByRole("button", { name: view === "grid" ? "网格视图" : "列表视图" }).click();
  await expect.poll(() => loadedCount(page), { timeout: 8000 }).toBe(20);
}

const scroll = (page: Page) => page.locator(".mp-content-scroll").first();
const rows = (page: Page) => page.getByRole("option");
const loadedCount = (page: Page) =>
  rows(page).first().getAttribute("aria-setsize").then((v) => Number(v ?? -1));
const indexById = (page: Page, id: string) =>
  rows(page).evaluateAll((els, wanted) => els.findIndex((el) => el.getAttribute("data-entry-id") === wanted), id);
const rowName = (page: Page) => rows(page).first().innerText().then((t) => t.split("\n")[0]!.slice(0, 12));

for (const width of [1440, 980]) {
  test(`brw_b18a_undo_keeps_items_scroll_and_pages (list) at ${width}px`, async ({ page }) => {
    await openScenario(page, width, false);
    await openDemoFolder(page, "list");

    // Scrolled two-page folder: page down, then delete the top row of the visible window.
    await scroll(page).evaluate((el) => { el.scrollTop = 260; });
    const id = (await rows(page).first().getAttribute("data-entry-id"))!;
    const name = await rowName(page);
    await rows(page).first().click();
    await rows(page).first().press("Delete");
    const victim = page.getByRole("option", { name: new RegExp(name) });
    await expect(victim).toHaveCount(0);
    // The optimistic remove reflows the list; capture the scroll position the undo must preserve.
    const topBefore = await scroll(page).evaluate((el) => el.scrollTop);

    await page.getByRole("button", { name: "撤销", exact: true }).click();
    const restored = page.getByRole("option", { name: new RegExp(name) });
    await expect(restored).toBeVisible();
    await expect(restored).toHaveAttribute("data-restoring", "true");
    await page.screenshot({ path: path.join(SHOT_DIR, `list-${width}-mid.png`) });

    // Page kept: no loading state, all pages still loaded, row back at its index, scroll unchanged.
    await expect(scroll(page).locator(".mp-files-loading-placeholder")).toHaveCount(0);
    expect(await loadedCount(page)).toBe(20);
    expect(await indexById(page, id)).toBe(0);
    expect(Math.abs((await scroll(page).evaluate((el) => el.scrollTop)) - topBefore)).toBeLessThanOrEqual(2);

    // The restore flag clears once the animation settles.
    await expect(restored).not.toHaveAttribute("data-restoring", { timeout: 5000 });
    await page.screenshot({ path: path.join(SHOT_DIR, `list-${width}-settled.png`) });
  });
}

for (const width of [1440, 980]) {
  test(`brw_b18 undo keeps pages in grid at ${width}px`, async ({ page }) => {
    await openScenario(page, width, false);
    await openDemoFolder(page, "grid");
    const id = (await rows(page).first().getAttribute("data-entry-id"))!;
    const name = await rowName(page);
    await rows(page).first().click();
    await rows(page).first().press("Delete");
    const victim = page.getByRole("option", { name: new RegExp(name) });
    await expect(victim).toHaveCount(0);
    await page.getByRole("button", { name: "撤销", exact: true }).click();
    const restored = page.getByRole("option", { name: new RegExp(name) });
    await expect(restored).toBeVisible();
    await expect(restored).toHaveAttribute("data-restoring", "true");
    await page.screenshot({ path: path.join(SHOT_DIR, `grid-${width}-mid.png`) });
    await expect(scroll(page).locator(".mp-files-loading-placeholder")).toHaveCount(0);
    expect(await loadedCount(page)).toBe(20);
    expect(await indexById(page, id)).toBe(0);
    await expect(restored).not.toHaveAttribute("data-restoring", { timeout: 5000 });
    await page.screenshot({ path: path.join(SHOT_DIR, `grid-${width}-settled.png`) });
  });
}

for (const width of [1440, 980]) {
  test(`brw_b18c reduced motion restores without a transform at ${width}px`, async ({ page }) => {
    await openScenario(page, width, true);
    await openDemoFolder(page, "list");
    const name = await rowName(page);
    await rows(page).first().click();
    await rows(page).first().press("Delete");
    const victim = page.getByRole("option", { name: new RegExp(name) });
    await expect(victim).toHaveCount(0);
    await page.getByRole("button", { name: "撤销", exact: true }).click();
    const restored = page.getByRole("option", { name: new RegExp(name) });
    await expect(restored).toBeVisible();
    await expect(restored).toHaveAttribute("data-restoring", "true");
    // Reduced motion: the tint/opacity fade runs but no transform animation is applied.
    await expect(restored).toHaveCSS("transform", "none");
    await page.screenshot({ path: path.join(SHOT_DIR, `reduced-${width}-mid.png`) });
    await expect(scroll(page).locator(".mp-files-loading-placeholder")).toHaveCount(0);
    await expect(restored).not.toHaveAttribute("data-restoring", { timeout: 5000 });
    await page.screenshot({ path: path.join(SHOT_DIR, `reduced-${width}-settled.png`) });
  });
}
