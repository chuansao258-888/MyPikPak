// LC-81: every bottom tray has icons only, and the name of an action stands above the bar as soon as the pointer is on it.
import path from "node:path";
import { expect, test, type Page } from "@playwright/test";
import { openNav, openSearch, signInAt, WORKSPACE_PAGES } from "./helpers/lc15-pages";
import { openScrapePage, showCollectionTreeIfNeeded } from "./helpers/library";
import { expectSingleOpenBar } from "./helpers/selectionBar";

const SHOTS = path.resolve(import.meta.dirname, "../../../test-results/lc81");
const CAPTION = ".mp-shell > .mp-tray-caption";
const EDGE = 8;

const openPage = (name: string) => WORKSPACE_PAGES.find((entry) => entry.name === name)!.open;
const all = (name: string) => async (page: Page, width: number) => {
  await openPage(name)(page, width);
  await page.keyboard.press("Control+a");
};

/** Every page with a tray, opened with its tray. */
const TRAYS: readonly { name: string; kind?: string; open: (page: Page, width: number) => Promise<void> }[] = [
  { name: "files", open: all("files-grid") },
  { name: "files-one", open: async (page, width) => {
    await openPage("files-grid")(page, width);
    await page.locator(".mp-main-col [data-entry-id]").first().click();
  } },
  { name: "recent", open: all("recent") },
  { name: "starred", open: all("starred") },
  { name: "search", open: async (page, width) => {
    await openSearch(page, width);
    await page.locator(".mp-search-results [data-entry-id]").first().click();
  } },
  { name: "collections", open: openCollectionEntry },
  { name: "pinned", open: all("pinned") },
  { name: "history", open: all("history") },
  { name: "shares", open: all("shares") },
  { name: "transfers", open: all("transfers-download") },
  { name: "scrape", open: async (page, width) => {
    await signInAt(page, width, "library", "&scrape=waiting");
    const scrape = await openScrapePage(page);
    await expect(scrape.locator(".mp-task-row").first()).toBeVisible();
    await page.getByRole("button", { name: "全选", exact: true }).click();
  } },
  { name: "trash", open: all("trash") },
  { name: "library", open: async (page, width) => {
    await openPage("library-works")(page, width);
    await page.locator(".mp-work-poster-wall button.mp-work-poster").first().click({ position: { x: 8, y: 8 } });
  } },
  // The preselected copies open the tray.
  { name: "duplicates", open: openPage("duplicates") },
  { name: "batch-rename", kind: "mp-action-tray", open: openRunningRename },
];

async function openCollectionEntry(page: Page, width: number) {
  await signInAt(page, width, "m7b");
  await page.getByRole("option").first().click({ button: "right" });
  await page.getByRole("menuitem", { name: "加入片单" }).click();
  await page.getByRole("menuitem", { name: "选择片单…" }).click();
  const picker = page.getByRole("dialog", { name: "加入片单" });
  await picker.getByRole("textbox", { name: "新片单名称" }).fill("托盘");
  await picker.getByRole("button", { name: "新建片单" }).click();
  await expect(picker.getByRole("checkbox", { name: "托盘" })).toBeChecked();
  await picker.getByRole("button", { name: "完成" }).click();
  await expect(picker).toHaveCount(0);
  await openNav(page, "影库");
  await page.getByRole("button", { name: "片单", exact: true }).click();
  await showCollectionTreeIfNeeded(page, width);
  await page.getByRole("region", { name: "片单树" }).getByRole("button", { name: "托盘", exact: true }).click();
  const scrim = page.locator(".mp-collection-drawer-scrim");
  if (await scrim.count()) await scrim.click();
  await page.getByRole("listbox", { name: "文件与文件夹列表" }).getByRole("option").first().click();
}

/** The first rename does not come back, so the tray of the running task stays. */
async function openRunningRename(page: Page, width: number) {
  await signInAt(page, width, "brn", "&writeDelayMs=600000");
  await page.getByRole("option").nth(0).click();
  await page.getByRole("option").nth(1).click({ modifiers: ["Control"] });
  await (await expectSingleOpenBar(page)).getByRole("button", { name: "批量重命名…" }).click();
  const dialog = page.getByRole("dialog", { name: "批量重命名" });
  await dialog.getByRole("button", { name: "编号" }).click();
  await dialog.getByRole("button", { name: "重命名 2 项" }).click();
  await expect(dialog.getByRole("button", { name: "停止", exact: true })).toBeVisible();
  await dialog.getByRole("button", { name: "关闭", exact: true }).first().click();
  await expect(dialog).toHaveCount(0);
}

/** Measures in the page: from the pointer event that enters an action to the change that shows its name. */
async function watchNames(page: Page) {
  await page.evaluate(() => {
    const seen = { name: "", entered: 0, after: -1 };
    (window as unknown as { lc81: typeof seen }).lc81 = seen;
    const actionOf = (target: EventTarget | null) => (target instanceof Element ? target.closest(".mp-tray-action") : null);
    // Between two elements of the page React answers the `pointerout` of the one, which comes before the
    // `pointerover` of the other, so the first of the two starts the watch.
    let current: Element | null = null;
    const enter = (target: EventTarget | null) => {
      const action = actionOf(target);
      if (action === current) return;
      current = action;
      if (action) Object.assign(seen, { name: action.querySelector("button")!.getAttribute("aria-label"), entered: performance.now(), after: -1 });
    };
    document.addEventListener("pointerout", (event) => enter(event.relatedTarget), true);
    document.addEventListener("pointerover", (event) => enter(event.target), true);
    new MutationObserver(() => {
      const caption = document.querySelector(".mp-tray-caption");
      if (seen.after < 0 && caption?.textContent === seen.name && caption.checkVisibility({ opacityProperty: true, visibilityProperty: true })) {
        seen.after = performance.now() - seen.entered;
      }
    }).observe(document.body, { childList: true, subtree: true, characterData: true });
  });
}

const seenName = (page: Page) => page.evaluate(() => (window as unknown as { lc81: { name: string; after: number } }).lc81);

for (const [width, height] of [[1440, 900], [980, 720]] as const) {
  for (const tray of TRAYS) {
    test(`lc81 the tray of ${tray.name} shows icons, and each name at once, at ${width}`, async ({ page }) => {
      test.setTimeout(90_000);
      await tray.open(page, width);
      const bar = await expectSingleOpenBar(page, tray.kind);
      await expect.poll(() => bar.evaluate((node) => node.getAnimations().length)).toBe(0);
      const buttons = bar.getByRole("button");
      const actions = bar.locator(".mp-tray-action");
      const count = await actions.count();
      expect(count).toBeGreaterThan(0);
      expect(await buttons.count(), "every button of the tray is an action").toBe(count);
      await watchNames(page);
      for (let index = 0; index < count; index += 1) {
        const button = buttons.nth(index);
        const name = (await button.getAttribute("aria-label"))!;
        expect(name.trim()).not.toBe("");
        await expect(button, name).toHaveText("");
        await expect(button, name).not.toHaveAttribute("title");
        await expect(button.locator("svg"), name).toHaveCount(1);
        const ink = () => button.evaluate((node) => getComputedStyle(node).color);
        const inkBefore = await ink();
        await actions.nth(index).hover();
        const caption = page.locator(CAPTION);
        await expect(caption).toHaveText(name);
        await expect(caption).toHaveAttribute("aria-hidden", "true");
        expect(await ink(), `${name}: the pointer changes the ground, not the ink`).toBe(inkBefore);
        const seen = await seenName(page);
        expect(seen.name).toBe(name);
        expect(seen.after, `${name}: ms from the pointer to the name`).toBeGreaterThanOrEqual(0);
        expect(seen.after, `${name}: ms from the pointer to the name`).toBeLessThanOrEqual(100);
        const [box, barBox, buttonBox] = [(await caption.boundingBox())!, (await bar.boundingBox())!, (await button.boundingBox())!];
        expect(box.x, name).toBeGreaterThanOrEqual(EDGE - 0.5);
        expect(box.x + box.width, name).toBeLessThanOrEqual(width - EDGE + 0.5);
        expect(box.y, name).toBeGreaterThanOrEqual(0);
        expect(Math.abs(barBox.y - (box.y + box.height) - EDGE), `${name}: distance to the bar`).toBeLessThanOrEqual(1);
        expect(Math.abs(box.x + box.width / 2 - (buttonBox.x + buttonBox.width / 2)), `${name}: centred on its button`).toBeLessThanOrEqual(1);
        expect([buttonBox.width, buttonBox.height], name).toEqual([40, 40]);
      }
      await page.screenshot({ path: path.join(SHOTS, `${tray.name}-${width}x${height}.png`) });
      await page.mouse.move(width / 2, 4);
      await expect(page.locator(CAPTION)).toHaveCount(0);
    });
  }

  test(`lc81 a running task and a selection keep one bar each at ${width}`, async ({ page }) => {
    test.setTimeout(90_000);
    await openRunningRename(page, width);
    const task = await expectSingleOpenBar(page, "mp-task-tray");
    const selection = page.locator('.mp-shell > .mp-selection-bar[data-open="true"]:not(.mp-task-tray)');
    await expect(selection).toHaveCount(1);
    await expect.poll(() => task.evaluate((node) => node.getAnimations().length)).toBe(0);
    const [upper, lower] = [(await task.boundingBox())!, (await selection.boundingBox())!];
    expect(Math.abs(lower.y - (upper.y + upper.height) - EDGE)).toBeLessThanOrEqual(1);
    for (const [bar, box] of [[task, upper], [selection, lower]] as const) {
      const button = bar.getByRole("button").first();
      await button.hover();
      const caption = page.locator(CAPTION);
      await expect(caption).toHaveText((await button.getAttribute("aria-label"))!);
      const name = (await caption.boundingBox())!;
      expect(Math.abs(box.y - (name.y + name.height) - EDGE), "the name stands above its own bar").toBeLessThanOrEqual(1);
    }
    await page.screenshot({ path: path.join(SHOTS, `two-${width}x${height}.png`) });
    await page.mouse.move(width / 2, 4);
    await page.keyboard.press("Escape");
    await expect(selection).toHaveCount(0);
    await expect.poll(async () => (await task.boundingBox())!.y).toBeCloseTo(lower.y, 0);
  });

  test(`lc81 a stopped task keeps the name of its disabled button at ${width}`, async ({ page }) => {
    test.setTimeout(90_000);
    await openRunningRename(page, width);
    const bar = await expectSingleOpenBar(page, "mp-action-tray");
    const stop = bar.getByRole("button", { name: "停止", exact: true });
    await stop.click();
    await expect(stop).toBeDisabled();
    // The press took the name away, and it stays away until the pointer comes again.
    await expect(page.locator(CAPTION)).toHaveCount(0);
    await page.mouse.move(width / 2, 4);
    await bar.locator(".mp-tray-action").hover();
    await expect(page.locator(CAPTION)).toHaveText("停止");
    expect(await stop.evaluate((node) => getComputedStyle(node.parentElement!).cursor)).toBe("default");
  });

  test(`lc81 the name keeps its ink on every wallpaper, stays in the window, and follows the keyboard at ${width}`, async ({ page }) => {
    await openPage("files-grid")(page, width);
    await page.keyboard.press("Control+a");
    const bar = await expectSingleOpenBar(page);
    await bar.locator(".mp-tray-action").first().hover();
    const caption = page.locator(CAPTION);
    await expect(caption).toBeVisible();
    const inks = await page.evaluate((selector) => {
      const root = document.documentElement;
      const looks = (node: Element) => [getComputedStyle(node).color, getComputedStyle(node).backgroundColor].join(" on ");
      const before = { ...root.dataset };
      const seen = ["dark", "light"].map((ink) => {
        Object.assign(root.dataset, { glassInk: ink, cardInk: ink, panelCardInk: ink });
        return { name: looks(document.querySelector(selector)!), bar: getComputedStyle(document.querySelector('.mp-selection-bar[data-open="true"]')!).color };
      });
      for (const key of ["glassInk", "cardInk", "panelCardInk"]) {
        if (before[key] === undefined) delete root.dataset[key];
        else root.dataset[key] = before[key];
      }
      return seen;
    }, CAPTION);
    expect(inks[0]!.bar, "the ink of the bar follows the wallpaper").not.toBe(inks[1]!.bar);
    expect(inks[0]!.name).toBe(inks[1]!.name);

    // Names this near to the edge do not occur in a centred bar, so the place is given by hand.
    for (const centre of [2, width - 2]) {
      const box = await caption.evaluate((node, x) => {
        (node as HTMLElement).style.setProperty("--tray-caption-centre", `${x}px`);
        const { left, right } = node.getBoundingClientRect();
        return { left, right };
      }, centre);
      expect(box.left).toBeGreaterThanOrEqual(EDGE - 0.5);
      expect(box.right).toBeLessThanOrEqual(width - EDGE + 0.5);
    }

    await page.mouse.move(width / 2, 4);
    await expect(caption).toHaveCount(0);
    const buttons = bar.getByRole("button");
    await buttons.first().focus();
    await page.keyboard.press("Tab");
    await expect(caption).toHaveText((await buttons.nth(1).getAttribute("aria-label"))!);
    await page.keyboard.press("Escape");
    await expect(caption).toHaveCount(0);
  });
}
