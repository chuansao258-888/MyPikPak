// Round 015 second UI pass: LC-46 (settings reachable in the narrow rail and by Ctrl+,),
// UI-34 (sticky library head keeps its gap under the toolbar) and UI-30 (scrolling filter
// rows keep room for border, focus ring and shadow).
import { expect, test, type Page } from "@playwright/test";
import { openLibraryImport } from "./helpers/library";

async function openLibrary(page: Page, width: number) {
  await page.setViewportSize({ width, height: width === 980 ? 720 : 900 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("/?scenario=library&chrome=hidden&delayMs=0", { timeout: 15_000 });
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await page.getByRole("button", { name: "影库", exact: true }).click();
  await expect(page.getByTestId("library-content-panel")).toBeVisible();
}

async function importSeeds(page: Page, width: number) {
  await openLibraryImport(page, width);
  const dialog = page.getByRole("dialog", { name: "导入到影库" });
  for (const name of ["A", "B"]) await dialog.getByRole("button", { name: `选择 影库示例 ${name}` }).click();
  await dialog.getByRole("button", { name: "导入", exact: true }).click();
  await expect(page.locator(".mp-work-poster-wall button.mp-work-poster").first()).toBeVisible();
}

test("LC-46 narrow rail exposes the settings gear above the account button and Ctrl+, opens it at 980", async ({ page }) => {
  await page.setViewportSize({ width: 980, height: 720 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("/?scenario=m7b&chrome=hidden&delayMs=0");
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();

  const sidebar = page.locator(".mp-sidebar");
  const settingsButton = sidebar.getByRole("button", { name: "设置", exact: true });
  const accountButton = sidebar.locator(".mp-sidebar-account-card");
  await expect(settingsButton).toBeVisible();
  const [settingsBox, accountBox] = await Promise.all([settingsButton.boundingBox(), accountButton.boundingBox()]);
  expect(settingsBox, "settings rail button box").not.toBeNull();
  expect(accountBox, "account button box").not.toBeNull();
  // Same 40 px rail slot as the navigation items, directly above the account button.
  expect(Math.round(settingsBox!.width)).toBe(40);
  expect(Math.round(settingsBox!.height)).toBe(40);
  expect(Math.abs(settingsBox!.x - accountBox!.x)).toBeLessThanOrEqual(1);
  expect(settingsBox!.y + settingsBox!.height).toBeLessThanOrEqual(accountBox!.y + 1);
  expect(accountBox!.y - (settingsBox!.y + settingsBox!.height)).toBeLessThanOrEqual(12);
  await expect(settingsButton).toHaveAttribute("title", "设置（Ctrl+,）");

  // By button: opens and returns focus to that button.
  await settingsButton.click();
  const dialog = page.getByRole("dialog", { name: "设置" });
  await expect(dialog).toBeVisible();
  await dialog.getByRole("button", { name: "关闭" }).click();
  await expect(dialog).toHaveCount(0);
  await expect(settingsButton).toBeFocused();

  // By shortcut, with no other focused control: opens and returns focus to the settings button.
  await page.evaluate(() => { (document.activeElement as HTMLElement | null)?.blur(); });
  await page.keyboard.press("Control+,");
  await expect(dialog).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(dialog).toHaveCount(0);
  await expect(settingsButton).toBeFocused();
});

for (const width of [1440, 980] as const) {
  test(`UI-34 library head keeps its gap under the account bar scrolled and unscrolled at ${width}`, async ({ page }) => {
    test.setTimeout(60_000);
    await openLibrary(page, width);
    await importSeeds(page, width);
    // Select one work so the row also carries 「已选 1 部」.
    await page.locator(".mp-work-poster-wall button.mp-work-poster").first().click();
    await expect(page.locator(".mp-library-sticky .mp-selection-header")).toBeVisible();

    const gaps = () => page.evaluate(() => {
      const bar = document.querySelector<HTMLElement>(".mp-toolbar")!.getBoundingClientRect();
      const segments = document.querySelector<HTMLElement>(".mp-library-sticky .mp-segmented")!.getBoundingClientRect();
      const summary = document.querySelector<HTMLElement>(".mp-library-sticky .mp-selection-header")?.getBoundingClientRect() ?? null;
      const page = document.querySelector<HTMLElement>(".mp-library-page")!.getBoundingClientRect();
      return {
        scrollTop: document.querySelector<HTMLElement>(".mp-library-panel")!.scrollTop,
        barBottom: bar.bottom,
        segmentsTop: segments.top,
        summaryTop: summary ? summary.top : null,
        headerTop: document.querySelector<HTMLElement>(".mp-library-sticky")!.getBoundingClientRect().top,
        pageTop: page.top,
      };
    });

    // The unscrolled state: the outer page scroll must not be able to slide the library panel
    // under the toolbar (it used to get the list ball-clearance padding and scroll ~42 px).
    await page.locator(".mp-library-panel").evaluate((element) => { element.scrollTop = 0; });
    const outerRange = await page.locator(".mp-content-scroll").evaluate((element) => element.scrollHeight - element.clientHeight);
    expect(outerRange, `outer page scroll range at ${width}`).toBeLessThanOrEqual(1);
    const before = await gaps();
    expect(before.scrollTop, "library page unscrolled").toBe(0);
    expect(before.segmentsTop - before.barBottom, `unscrolled segments gap at ${width}`).toBeGreaterThanOrEqual(8);
    expect(before.summaryTop, "selection summary present").not.toBeNull();
    expect(before.summaryTop! - before.barBottom, `unscrolled summary gap at ${width}`).toBeGreaterThanOrEqual(8);

    await page.locator(".mp-library-panel").evaluate((element) => { element.scrollTop = 320; });
    await expect.poll(async () => (await gaps()).scrollTop).toBeGreaterThan(200);
    const after = await gaps();
    // The sticky block is pinned: its top did not travel with the scrolled content.
    expect(Math.abs(after.headerTop - before.headerTop)).toBeLessThanOrEqual(2);
    expect(after.segmentsTop - after.barBottom, `scrolled segments gap at ${width}`).toBeGreaterThanOrEqual(8);
    expect(after.summaryTop! - after.barBottom, `scrolled summary gap at ${width}`).toBeGreaterThanOrEqual(8);
  });

  test(`UI-30 scrolling filter rows keep every chip box plus 2 px inside the row at ${width}`, async ({ page }) => {
    test.setTimeout(60_000);
    await openLibrary(page, width);
    await importSeeds(page, width);

    const rows = await page.evaluate(() => {
      const result: {
        selector: string;
        overflowX: string;
        container: { top: number; bottom: number; left: number; right: number };
        children: { top: number; bottom: number; left: number; right: number }[];
      }[] = [];
      for (const selector of [".mp-library-entity-pickers", ".mp-library-state-chips"]) {
        const container = document.querySelector<HTMLElement>(selector);
        if (!container) continue;
        const style = getComputedStyle(container);
        if (style.overflowX !== "auto" && style.overflowX !== "scroll") continue;
        const rect = container.getBoundingClientRect();
        const children = Array.from(container.children).map((child) => {
          const box = child.getBoundingClientRect();
          return { top: box.top, bottom: box.bottom, left: box.left, right: box.right };
        });
        result.push({
          selector,
          overflowX: style.overflowX,
          container: { top: rect.top, bottom: rect.bottom, left: rect.left, right: rect.right },
          children,
        });
      }
      return result;
    });

    expect(rows.map((row) => row.selector)).toContain(".mp-library-state-chips");
    for (const row of rows) {
      expect(row.children.length, `${row.selector} has chips`).toBeGreaterThan(0);
      for (const child of row.children) {
        expect(child.top, `${row.selector} upper border + focus ring room`).toBeGreaterThanOrEqual(row.container.top + 2);
        expect(child.bottom, `${row.selector} lower border + shadow room`).toBeLessThanOrEqual(row.container.bottom - 2);
      }
    }
  });
}

for (const width of [1440, 980]) {
  test(`UI-54 both clicks of a double click reach the entry under the opening selection bar at ${width}`, async ({ page }) => {
    await page.setViewportSize({ width, height: width === 980 ? 720 : 900 });
    await page.goto("/?scenario=m7a&chrome=hidden&delayMs=0&driveTest=1");
    await page.getByRole("button", { name: "使用 Google 登录" }).click();
    await page.getByRole("button", { name: "列表视图" }).click();
    await page.getByRole("option").first().click();
    const bar = page.locator('.mp-selection-bar[data-open="true"]');
    const box = (await bar.boundingBox())!;
    // The button next to the middle: the bar unfolds from there.
    const button = await bar.evaluate((node) => {
      const middle = node.getBoundingClientRect().left + node.getBoundingClientRect().width / 2;
      const centres = [...node.querySelectorAll("button:enabled")].map((item) => item.getBoundingClientRect()).map((rect) => rect.left + rect.width / 2);
      return centres.sort((a, b) => Math.abs(a - middle) - Math.abs(b - middle))[0]!;
    });
    await page.keyboard.press("Escape");
    await expect(page.locator('.mp-selection-bar[data-open="true"]')).toHaveCount(0);
    // The entry in the middle of the place where the bar opens.
    const [x, y] = [box.x + box.width / 2, box.y + box.height / 2];
    const entry = await page.evaluate(async ([left, top]) => {
      const entryAt = () => document.elementFromPoint(left!, top!)?.closest("[role=option]")?.getAttribute("data-entry-id") ?? null;
      document.addEventListener("dblclick", (event) => {
        document.body.dataset.doubleClicked = (event.target as Element).closest("[role=option]")?.getAttribute("data-entry-id") ?? "none";
      }, true);
      return entryAt();
    }, [x, y]);
    expect(entry).not.toBeNull();
    await page.mouse.dblclick(x, y, { delay: 60 });
    await expect(page.locator("body")).toHaveAttribute("data-double-clicked", entry!);
    // A pointer that moves to a button of the bar is no second click: the button works at once.
    await page.reload();
    await page.getByRole("button", { name: "使用 Google 登录" }).click();
    await page.evaluate(() => document.addEventListener("click", (event) => {
      document.body.dataset.clicked = (event.target as Element).closest(".mp-selection-bar") ? "bar" : "other";
    }, true));
    const first = (await page.getByRole("option").first().boundingBox())!;
    await page.mouse.click(first.x + first.width / 2, first.y + first.height / 2);
    await page.mouse.move(button, y);
    await expect(page.locator(":root[data-second-click]")).toHaveCount(0, { timeout: 200 });
    await page.mouse.click(button, y);
    await expect(page.locator("body")).toHaveAttribute("data-clicked", "bar");
  });
}
