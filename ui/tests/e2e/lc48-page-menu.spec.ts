// LC-48 (live-check round 015): a right click anywhere on the panel of a page opens a menu.
import { expect, test, type Page } from "@playwright/test";
import { openNav, shoot, signInAt, WORKSPACE_PAGES } from "./helpers/lc15-pages";

test.use({ launchOptions: { ignoreDefaultArgs: ["--hide-scrollbars"] } });

const PAGE_MENU = '[role="menu"][aria-label$="空白处操作"]';

/** RCM-1, written out: what keeps the right click it had. Everything else answers with a menu. */
const EXCEPTIONS = {
  "text field": 'input:not([type="checkbox"]):not([type="radio"]), textarea, [contenteditable="true"]',
  "floating ball": ".mp-bubble-ball",
  toast: ".mp-toast",
  dialog: '[role="dialog"], [role="alertdialog"]',
} as const;

const COLUMNS = 14;
const ROWS = 12;

/** A grid of points over the panel, its edges included; the title points of the ruling come on top. */
async function hitMap(page: Page) {
  const box = (await page.locator(".mp-main-col").boundingBox())!;
  // From the gap beside the sidebar to the right edge. Upwards and leftwards, so that the menu of
  // one point seldom covers the next one and RCM-3 is walked through as well.
  const left = box.x - 4;
  const points = Array.from({ length: ROWS * COLUMNS }, (_, index) => ({
    x: left + ((box.x + box.width - 14 - left) * (index % COLUMNS)) / (COLUMNS - 1),
    y: box.y + 3 + ((box.height - 6) * Math.floor(index / COLUMNS)) / (ROWS - 1),
  })).reverse();
  for (const y of [28, 68, 95]) points.push({ x: left, y }, { x: left + 168, y });
  // What the right click itself has met; a toast may come up between a look and the click.
  await page.evaluate((exceptions) => {
    window.addEventListener("contextmenu", (event) => {
      const node = event.target as Element;
      const rule = Object.entries(exceptions).find(([, selector]) => node.closest(selector))?.[0] ?? "";
      Object.assign(document.documentElement.dataset, { hitRule: rule, hitNode: `${node.tagName.toLowerCase()}.${node.getAttribute("class") ?? ""}` });
    }, true);
  }, EXCEPTIONS);
  const dead: string[] = [];
  const seen = { page: 0, item: 0, exception: 0 };
  for (const { x, y } of points) {
    const covered = await page.evaluate(([px, py]) => Boolean(document.elementFromPoint(px!, py!)?.closest('[role="menu"]')), [x, y]);
    if (covered) {
      await page.keyboard.press("Escape");
      await expect(page.locator('[role="menu"]')).toHaveCount(0);
    }
    await page.mouse.click(x, y, { button: "right" });
    const { hitRule, hitNode } = await page.evaluate(() => ({ ...document.documentElement.dataset }));
    if (hitRule) { seen.exception += 1; continue; }
    const kind = await page.evaluate((selector) => {
      const menus = [...document.querySelectorAll('[role="menu"]')];
      if (menus.length !== 1) return `${menus.length} menus`;
      return menus[0]!.matches(selector) ? "page" : "item";
    }, PAGE_MENU);
    if (kind === "page" || kind === "item") seen[kind] += 1;
    else dead.push(`${Math.round(x)},${Math.round(y)} ${hitNode}: ${kind}`);
  }
  await page.keyboard.press("Escape");
  await expect(page.locator('[role="menu"]')).toHaveCount(0);
  return { dead, seen };
}

for (const width of [1440, 980] as const) {
  for (const entry of WORKSPACE_PAGES) {
    test(`RCM-1 RCM-2 the whole panel of ${entry.name} answers at ${width}`, async ({ page }) => {
      test.setTimeout(120_000);
      await entry.open(page, width);
      const { dead, seen } = await hitMap(page);
      expect(dead, JSON.stringify(seen)).toEqual([]);
      expect(seen.page, "the page menu opened").toBeGreaterThan(0);

      // The page menu at the title, for the eye and for LC-43: it stays inside the window.
      await page.mouse.click(width === 980 ? 110 : 260, 68, { button: "right" });
      const menu = page.locator(PAGE_MENU);
      await expect(menu).toBeVisible();
      await expect(menu.getByRole("menuitem").first()).toBeVisible();
      const box = (await menu.boundingBox())!;
      expect(box.x).toBeGreaterThanOrEqual(0);
      expect(box.x + box.width).toBeLessThanOrEqual(width);
      expect(box.y + box.height).toBeLessThanOrEqual(width === 980 ? 720 : 900);
      // An entry that cannot run looks like it, whatever page it is on.
      for (const item of await menu.getByRole("menuitem").all()) {
        const [off, opacity] = await item.evaluate((node: HTMLButtonElement) => [node.disabled, Number(getComputedStyle(node).opacity)] as const);
        expect(opacity < 0.6, await item.innerText()).toBe(off);
      }
      await shoot(page, `rcm2-${entry.name}-${width}.png`);
    });
  }

  test(`RCM-3 one right click closes the open menu and opens the right one at ${width}`, async ({ page }) => {
    await signInAt(page, width, "m7a");
    const cards = page.locator(".mp-file-grid [role=option]");
    const menu = page.locator('[role="menu"]');
    const pageMenu = page.locator(PAGE_MENU);
    await page.mouse.click(260, 68, { button: "right" });
    await expect(pageMenu).toBeVisible();
    // UI-45: opened with the mouse, the first item has the focus and shows no ring before the first key.
    const ring = () => page.evaluate(() => {
      const item = document.activeElement!;
      return { inMenu: Boolean(item.closest('[role="menu"]')), outline: getComputedStyle(item).outlineStyle };
    });
    expect(await ring()).toEqual({ inMenu: true, outline: "none" });
    await page.keyboard.press("ArrowDown");
    expect(await ring()).toEqual({ inMenu: true, outline: "solid" });
    await shoot(page, `ui45-ring-after-key-${width}.png`);
    const last = cards.nth(3);
    await last.click({ button: "right" });
    await expect(menu).toHaveCount(1);
    await expect(pageMenu).toHaveCount(0);
    await expect(last).toHaveAttribute("aria-selected", "true");
    // And back: from the menu of an item to the page menu, at the new place.
    await page.mouse.click(300, 68, { button: "right" });
    await expect(menu).toHaveCount(1);
    await expect(pageMenu).toBeVisible();
    const box = (await pageMenu.boundingBox())!;
    expect(Math.abs(box.x - 300)).toBeLessThanOrEqual(4);
    expect(Math.abs(box.y - 68)).toBeLessThanOrEqual(4);
    // A page menu that is already open moves to the new point.
    await page.mouse.click(700, 68, { button: "right" });
    await expect(menu).toHaveCount(1);
    expect(Math.abs((await pageMenu.boundingBox())!.x - 700)).toBeLessThanOrEqual(4);
  });

  test(`RCM-4 the page menu keeps the selection, the selection bar has its own menu at ${width}`, async ({ page }) => {
    test.setTimeout(90_000);
    for (const name of ["shares", "files-grid", "trash"]) {
      await WORKSPACE_PAGES.find((entry) => entry.name === name)!.open(page, width);
      const selected = page.locator('.mp-main-col [aria-selected="true"]:visible');
      await page.keyboard.press("Control+a");
      await expect(selected.first()).toBeVisible();
      const before = await selected.count();
      expect(before).toBeGreaterThan(0);
      await page.mouse.click(260, 68, { button: "right" });
      await expect(page.locator(PAGE_MENU)).toBeVisible();
      expect(await selected.count(), `${name}: selection behind the page menu`).toBe(before);
      await page.keyboard.press("Escape");
      expect(await selected.count(), `${name}: selection after the page menu`).toBe(before);

      const bar = page.locator(".mp-selection-bar:visible");
      await bar.click({ button: "right", position: { x: 8, y: Math.round((await bar.boundingBox())!.height / 2) } });
      const menu = page.getByRole("menu", { name: "所选项操作" });
      await expect(menu).toBeVisible();
      await shoot(page, `rcm1-selection-bar-${name}-${width}.png`);
      await page.keyboard.press("Escape");
      expect(await selected.count(), `${name}: selection after the bar menu`).toBe(before);
    }
  });

  test(`RCM-2 the empty part of the 片单 tree and a refresh from the page menu at ${width}`, async ({ page }) => {
    await WORKSPACE_PAGES.find((entry) => entry.name === "collections")!.open(page, width);
    const tree = page.getByRole("region", { name: "片单树" });
    const box = (await tree.boundingBox())!;
    await page.mouse.click(box.x + box.width / 2, box.y + box.height - 24, { button: "right" });
    await expect(page.locator(PAGE_MENU)).toBeVisible();
    await expect(page.locator(PAGE_MENU).getByRole("menuitem", { name: "新建片单" })).toBeVisible();
    await shoot(page, `rcm2-tree-${width}.png`);
  });

  test(`B4 a right click on one transfer row offers what its … button offers at ${width}`, async ({ page }) => {
    // In this scenario the running transfer never ends, so no row leaves the list while they are compared.
    await signInAt(page, width, "ui-active-transfers");
    await openNav(page, "传输");
    const rows = page.locator(".mp-task-list [role=option]");
    await expect(rows.first()).toBeVisible();
    await expect(page.locator('.mp-task-list [data-state="running"]')).toHaveCount(1);
    const menu = page.getByRole("menu", { name: "传输操作" });
    const labels = async () => (await menu.getByRole("menuitem").allTextContents()).map((text) => text.trim());
    const count = await rows.count();
    let compared = 0;
    for (let index = 0; index < count; index += 1) {
      const row = rows.nth(index);
      const name = (await row.locator(".mp-task-name").textContent())!.trim();
      const buttons = (await row.locator(".mp-task-actions button").evaluateAll((list) =>
        list.map((button) => button.getAttribute("aria-label") ?? button.textContent ?? "")))
        .map((label) => label.replace(name, "").trim());
      expect(buttons.length, `row ${index} has buttons of its own`).toBeGreaterThan(0);
      await row.click({ button: "right", position: { x: 80, y: 12 } });
      await expect(menu).toBeVisible();
      const byMouse = await labels();
      if (index === 0) await shoot(page, `b4-row-menu-${width}.png`);
      await page.keyboard.press("Escape");
      expect(byMouse, `row ${index}`).toEqual(buttons);
      compared += 1;
    }
    expect(compared).toBeGreaterThan(1);
  });
}

test("RCM-1 a text field keeps the menu of the web view, the page behind a dialog stays silent", async ({ page }) => {
  await signInAt(page, 1440, "m7a");
  const prevented = await page.evaluate(() => new Promise<boolean>((resolve) => {
    window.addEventListener("contextmenu", (event) => { setTimeout(() => resolve(event.defaultPrevented)); }, { once: true });
    const field = document.querySelector("input")!;
    field.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, button: 2 }));
  }));
  expect(prevented).toBe(false);
  await expect(page.locator('[role="menu"]')).toHaveCount(0);
  await page.keyboard.press("Control+Shift+N");
  await expect(page.getByRole("dialog")).toBeVisible();
  await page.mouse.click(700, 68, { button: "right" });
  await expect(page.locator('[role="menu"]')).toHaveCount(0);
});
