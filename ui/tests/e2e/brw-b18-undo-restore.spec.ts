import { expect, test, type Locator, type Page } from "@playwright/test";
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

// The demo folder paginates like production (8 rows/page): open it, switch view, and wait until
// DRV-R1 has loaded all three pages (BRW-B18-R2: the revalidation must keep these tail pages).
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

// BRW-B18-R3: the restore tint is an ::after overlay — the element's own background must keep
// honouring the base/selected tokens for the whole 1200 ms.
const backgroundColor = (target: Locator) => target.evaluate((el) => getComputedStyle(el).backgroundColor);
const overlayColor = (target: Locator) =>
  target.evaluate((el) => getComputedStyle(el, "::after").backgroundColor);
const normalizeColor = (target: Locator, cssColor: string) =>
  target.evaluate((_el, value) => {
    const probe = document.createElement("div");
    probe.style.display = "none";
    probe.style.color = value;
    document.body.appendChild(probe);
    const rgb = getComputedStyle(probe).color;
    probe.remove();
    return rgb;
  }, cssColor);
const token = (target: Locator, name: string) =>
  target.evaluate((el, property) => getComputedStyle(el).getPropertyValue(property), name);

// BRW-B18-R8: record every Web Animations call so the reduced-motion run can prove the 120 ms
// opacity entrance actually ran and no transform animation was applied to the restored row.
async function installAnimateRecorder(page: Page) {
  await page.evaluate(() => {
    const w = window as unknown as { __mpAnimations: { entryId: string | null; duration: number | string | undefined; opacity: boolean; transform: boolean }[] };
    w.__mpAnimations = [];
    const orig = Element.prototype.animate;
    Element.prototype.animate = function (this: Element, keyframes: Keyframe[], options?: KeyframeAnimationOptions | number) {
      const frames = Array.isArray(keyframes) ? keyframes : [keyframes as Keyframe];
      w.__mpAnimations.push({
        entryId: this.getAttribute("data-entry-id"),
        duration: typeof options === "object" && options ? (options.duration as number | undefined) : undefined,
        opacity: frames.some((frame) => frame && "opacity" in frame),
        transform: frames.some((frame) => frame && "transform" in frame),
      });
      return (orig as (this: Element, k: unknown, o: unknown) => Animation).call(this, keyframes as unknown as Record<string, unknown>[], options);
    };
  });
}
const animationsFor = (page: Page, entryId: string) =>
  page.evaluate((wanted) => ((window as unknown as { __mpAnimations: { entryId: string | null; duration: number | string | undefined; opacity: boolean; transform: boolean }[] }).__mpAnimations
    ?? []).filter((animation) => animation.entryId === wanted), entryId);

for (const width of [1440, 980]) {
  test(`brw_b18a_undo_keeps_items_scroll_and_pages (list) at ${width}px`, async ({ page }) => {
    await openScenario(page, width, false);
    await openDemoFolder(page, "list");

    // Scrolled two-page folder: page down, then delete the top row of the visible window.
    await scroll(page).evaluate((el) => { el.scrollTop = 260; });
    const id = (await rows(page).first().getAttribute("data-entry-id"))!;
    const name = await rowName(page);
    const baseBg = await backgroundColor(rows(page).first());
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

    // BRW-B18-R3: while the tint runs, the row's own background is untouched (base token), the
    // overlay carries the tint colour, and selecting the row shows the selected token (polled
    // past the background-color transition).
    expect(await backgroundColor(restored)).toBe(baseBg);
    const tintToken = await normalizeColor(restored, await token(restored, "--color-accent-tint-row"));
    expect(await overlayColor(restored)).toBe(tintToken);
    // After the colours: they are there for 1200 ms only, and a picture can take that long.
    await page.screenshot({ path: path.join(SHOT_DIR, `list-${width}-mid.png`) });
    // Page kept: no loading state, all three pages still loaded after the page-1-only
    // revalidation settle (BRW-B18-R2), row back at its index, scroll unchanged.
    await expect(scroll(page).locator(".mp-files-loading-placeholder")).toHaveCount(0);
    await expect.poll(() => loadedCount(page), { timeout: 8000 }).toBe(20);
    expect(await indexById(page, id)).toBe(0);
    expect(Math.abs((await scroll(page).evaluate((el) => el.scrollTop)) - topBefore)).toBeLessThanOrEqual(2);

    // Playwright can scroll an overscanned row into view on click. Measure undo first.
    await restored.click();
    await expect(restored).toHaveAttribute("aria-selected", "true");
    await expect.poll(() => backgroundColor(restored), { timeout: 3000 }).toBe(tintToken);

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
    const baseBg = await backgroundColor(rows(page).first());
    await rows(page).first().click();
    await rows(page).first().press("Delete");
    const victim = page.getByRole("option", { name: new RegExp(name) });
    await expect(victim).toHaveCount(0);
    await page.getByRole("button", { name: "撤销", exact: true }).click();
    const restored = page.getByRole("option", { name: new RegExp(name) });
    await expect(restored).toBeVisible();
    await expect(restored).toHaveAttribute("data-restoring", "true");

    // BRW-B18-R3 (grid): base background intact under the tint; the overlay holds the selected
    // card colour; selection styling stays visible during the 1200 ms (polled past the transition).
    expect(await backgroundColor(restored)).toBe(baseBg);
    const tintToken = await normalizeColor(restored, await token(restored, "--surface-card-selected-bg"));
    expect(await overlayColor(restored)).toBe(tintToken);
    // After the colours: they are there for 1200 ms only, and a picture can take that long.
    await page.screenshot({ path: path.join(SHOT_DIR, `grid-${width}-mid.png`) });
    await restored.click();
    await expect(restored).toHaveAttribute("aria-selected", "true");
    await expect.poll(() => backgroundColor(restored), { timeout: 3000 }).toBe(tintToken);

    // BRW-B18-R2: the page-1 revalidation keeps the two tail pages loaded (the fake pages like
    // production: 8 rows/page), so nothing collapses back to the first page.
    await expect(scroll(page).locator(".mp-files-loading-placeholder")).toHaveCount(0);
    await expect.poll(() => loadedCount(page), { timeout: 8000 }).toBe(20);
    expect(await indexById(page, id)).toBe(0);
    await expect(restored).not.toHaveAttribute("data-restoring", { timeout: 5000 });
    await page.screenshot({ path: path.join(SHOT_DIR, `grid-${width}-settled.png`) });
  });
}

for (const width of [1440, 980]) {
  test(`brw_b18c reduced motion restores without a transform at ${width}px`, async ({ page }) => {
    await openScenario(page, width, true);
    await openDemoFolder(page, "list");
    const id = (await rows(page).first().getAttribute("data-entry-id"))!;
    const name = await rowName(page);
    await rows(page).first().click();
    await rows(page).first().press("Delete");
    const victim = page.getByRole("option", { name: new RegExp(name) });
    await expect(victim).toHaveCount(0);
    await installAnimateRecorder(page);
    await page.getByRole("button", { name: "撤销", exact: true }).click();
    const restored = page.getByRole("option", { name: new RegExp(name) });
    await expect(restored).toBeVisible();
    await expect(restored).toHaveAttribute("data-restoring", "true");
    // Reduced motion: the entrance is the 120 ms opacity animation actually played, and no
    // transform animation runs on the restored row (BRW-B18-R8).
    await expect.poll(() => animationsFor(page, id).then((list) =>
      list.some((animation) => animation.opacity && animation.duration === 120))).toBe(true);
    expect((await animationsFor(page, id)).every((animation) => !animation.transform)).toBe(true);
    await expect(restored).toHaveCSS("transform", "none");
    await page.screenshot({ path: path.join(SHOT_DIR, `reduced-${width}-mid.png`) });
    await expect(scroll(page).locator(".mp-files-loading-placeholder")).toHaveCount(0);
    await expect.poll(() => loadedCount(page), { timeout: 8000 }).toBe(20);
    await expect(restored).not.toHaveAttribute("data-restoring", { timeout: 5000 });
    await page.screenshot({ path: path.join(SHOT_DIR, `reduced-${width}-settled.png`) });
  });
}
