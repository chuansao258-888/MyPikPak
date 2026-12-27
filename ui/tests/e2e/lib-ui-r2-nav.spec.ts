import path from "node:path";
import { expect, test, type Page } from "@playwright/test";
import { expectCleanSweep } from "./helpers/header";
import { openLibraryImport } from "./helpers/library";

async function setupLibrary(page: Page, width: number, works = 40) {
  await page.setViewportSize({ width, height: width <= 1120 ? 720 : 900 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto(`/?scenario=library&chrome=hidden&delayMs=0&libraryWorks=${works}`, { timeout: 15_000 });
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await page.getByRole("button", { name: "影库", exact: true }).click();
  await expect(page.getByRole("heading", { name: "影库", exact: true })).toBeVisible();
  await openLibraryImport(page, width);
  const dialog = page.getByRole("dialog", { name: "导入到影库" });
  await dialog.getByRole("button", { name: "选择 影库示例 A" }).click();
  await dialog.getByRole("button", { name: "选择 影库示例 B" }).click();
  await dialog.getByRole("button", { name: "导入", exact: true }).click();
  await expect(page.getByText(`${works} 部作品`, { exact: true })).toBeVisible();
  await expect(page.locator(".mp-work-poster-wall .mp-work-poster-card").first()).toBeVisible();
}

async function openWorkFromWall(page: Page) {
  // The wall is virtualised: reveal it, let the scroll frame settle, then open
  // whichever first row is rendered.
  const wall = page.locator(".mp-work-poster-wall");
  await wall.scrollIntoViewIfNeeded();
  await page.waitForTimeout(350);
  await wall.locator(".mp-work-poster-title").first().dblclick();
  await expect(page.locator(".mp-work-heading h1")).toBeVisible();
}

/** LUR2-5: the path is the 面包屑 nav; 影库 returns to the wall. */
async function clickCrumb(page: Page, name: string) {
  await page.getByRole("navigation", { name: "面包屑" }).getByRole("button", { name, exact: true }).click();
}

interface StickyBoxes {
  title: DOMRectLike | null;
  segments: DOMRectLike | null;
  meta: DOMRectLike | null;
}
interface DOMRectLike { x: number; y: number; width: number; height: number }

async function stickyBoxes(page: Page): Promise<StickyBoxes> {
  return page.evaluate(() => {
    const read = (selector: string) => {
      const node = document.querySelector<HTMLElement>(selector);
      if (!node) return null;
      const rect = node.getBoundingClientRect();
      return { x: rect.x, y: rect.y, width: rect.width, height: rect.height };
    };
    return {
      title: read(".mp-library-sticky .mp-content-title-row"),
      segments: read(".mp-library-sticky .mp-segmented"),
      meta: read(".mp-library-sticky .mp-page-meta"),
    };
  });
}

/** R12: 0 / 40 / 90 / 150 ms after the switch; sticky boxes must not move. */
async function sampleAfterSwitch(page: Page, act: () => Promise<void>) {
  const before = await stickyBoxes(page);
  await act();
  const frames = [await stickyBoxes(page)];
  for (const delay of [40, 50, 60]) {
    await page.waitForTimeout(delay);
    frames.push(await stickyBoxes(page));
  }
  return { before, frames };
}

function expectSameBoxes(actual: DOMRectLike | null, expected: DOMRectLike | null) {
  expect(actual).not.toBeNull();
  expect(expected).not.toBeNull();
  for (const key of ["x", "y", "width", "height"] as const) {
    expect(Math.abs(actual![key] - expected![key]), `${key} moved`).toBeLessThanOrEqual(0.5);
  }
}

for (const width of [1440, 980]) {
  test(`lur2_breadcrumb_entity_path_navigates_each_level at ${width}`, async ({ page }) => {
    await setupLibrary(page, width);

    // 作品墙 → 作品: 影库 / <作品>; 影库 returns to the wall.
    await openWorkFromWall(page);
    const trail = page.getByRole("navigation", { name: "面包屑" });
    await expect(trail.getByRole("button", { name: "影库", exact: true })).toBeVisible();
    await clickCrumb(page, "影库");
    await expect(page.locator(".mp-work-poster-wall .mp-work-poster-card").first()).toBeVisible();

    // 作品 → 系列实体页: 影库 / 系列 / <实体名>.
    await openWorkFromWall(page);
    const seriesName = await page.locator(".mp-lib-meta dt", { hasText: "系列" }).evaluate((dt) => dt.nextElementSibling?.querySelector("button")?.textContent ?? "");
    expect(seriesName.length).toBeGreaterThan(0);
    await page.getByRole("button", { name: seriesName, exact: true }).click();
    await expect(page.locator(".mp-lib-entity-header h1")).toHaveText(seriesName);
    await expect(page.getByRole("navigation", { name: "面包屑" })).toContainText("系列");

    // 实体页 → 作品: 影库 / 系列 / <实体名> / <作品>; each middle crumb is its own level.
    const entityCard = page.locator(".mp-work-poster-wall .mp-work-poster-title").first();
    await entityCard.dblclick();
    await expect(page.locator(".mp-work-heading h1")).toBeVisible();
    const workTrail = page.getByRole("navigation", { name: "面包屑" });
    await expect(workTrail).toContainText("影库");
    await expect(workTrail).toContainText("系列");
    await expect(workTrail).toContainText(seriesName);
    await clickCrumb(page, seriesName);
    await expect(page.locator(".mp-lib-entity-header h1")).toHaveText(seriesName);

    await clickCrumb(page, "系列");
    await expect(page.locator(".mp-library-entity-tools")).toBeVisible();
    await expect(page.locator(".mp-segmented button[aria-pressed='true']")).toHaveText("系列");
  });
}

// Review ui11/ui12 F2: the wall reads 96 works in a page and has to read two more to reach the work.
for (const width of [1440, 980]) {
  test(`lur2_r4 a work of the third page is back at its place after its actor and the crumb 影库 at ${width}`, async ({ page }) => {
    test.setTimeout(60_000);
    await setupLibrary(page, width, 240);
    const panel = page.getByTestId("library-content-panel");
    // The newest work stands first, so this one is the 231st.
    const card = page.locator('.mp-work-poster-wall [data-work-id="lib-work-10"]');
    await expect.poll(async () => {
      await panel.evaluate((node) => { node.scrollTop = node.scrollHeight; });
      return card.count();
    }).toBe(1);
    await card.evaluate((node) => { node.scrollIntoView({ block: "center" }); });
    await expect(card).toBeInViewport({ ratio: 1 });
    const top = () => card.evaluate((node) => node.getBoundingClientRect().top);
    const place = await top();

    await card.locator(".mp-work-poster-title").dblclick();
    await expect(page.locator(".mp-work-heading h1")).toBeVisible();
    await page.locator(".mp-lib-person").first().click();
    await expect(page.locator(".mp-lib-entity-header h1")).toBeVisible();
    await expect(page.locator(".mp-work-poster-wall .mp-work-poster-card").first()).toBeVisible();
    await clickCrumb(page, "影库");

    await expect(page.locator(".mp-lib-entity-header")).toHaveCount(0);
    await expect(card).toBeFocused();
    await expect(card).toBeInViewport({ ratio: 1 });
    await expect.poll(async () => Math.abs(await top() - place)).toBeLessThanOrEqual(4);
  });
}

for (const width of [1440, 1024, 980]) {
  test(`lur2_r11_header_rail_stable at ${width}`, async ({ page }) => {
    await setupLibrary(page, width);
    const segments = page.locator(".mp-library-sticky .mp-segmented");
    const readRail = async () => {
      const box = await segments.boundingBox();
      const tools = await page.locator(".mp-lib-header-tools").boundingBox();
      const summary = page.locator(".mp-lib-header .mp-selection-header");
      const slot = (await summary.count()) > 0 ? await summary.first().boundingBox() : null;
      const row = await page.locator(".mp-library-sticky .mp-content-title-row").boundingBox();
      expect(box && tools && row).toBeTruthy();
      return {
        x: box!.x,
        segmentsRight: box!.x + box!.width,
        toolsLeft: tools!.x,
        toolsRight: tools!.x + tools!.width,
        slotLeft: slot?.x ?? null,
        slotRight: slot ? slot.x + slot.width : null,
        rowRight: row!.x + row!.width,
      };
    };
    const xs: number[] = [];
    for (const name of ["作品", "演员", "系列", "厂商", "标签"]) {
      const rail = await readRail();
      xs.push(rail.x);
      // R11 / UI-8: empty selection has no hole; tools align to right edge without overlapping segments.
      expect(rail.segmentsRight).toBeLessThanOrEqual(rail.toolsLeft + 0.5);
      expect(rail.slotLeft).toBeNull();
      expect(Math.abs(rail.rowRight - rail.toolsRight)).toBeLessThanOrEqual(2);
      if (name !== "标签") await segments.getByRole("button", { name, exact: true }).click();
    }

    await page.getByRole("button", { name: "作品", exact: true }).click();
    const posters = page.locator(".mp-work-poster-wall button.mp-work-poster");
    await posters.first().scrollIntoViewIfNeeded();
    await posters.first().click();
    await expect(page.locator(".mp-work-poster-card[aria-selected='true']").first()).toBeVisible();
    await expect(page.locator(".mp-lib-header .mp-selection-header")).toContainText("1");
    await expect(page.locator('.mp-lib-header .mp-selection-header button[aria-label="取消选择"]')).toBeVisible();
    const oneRail = await readRail();
    expect(oneRail.slotLeft).not.toBeNull();
    expect(oneRail.toolsRight).toBeLessThanOrEqual(oneRail.slotLeft! + 0.5);
    expect(oneRail.slotRight!).toBeLessThanOrEqual(oneRail.rowRight + 0.5);
    xs.push(oneRail.x);

    // R11/NAV-CR-8: selection 0 → N → 0 never moves the segment bar.
    // The floating selection bar covers the wall's bottom rows at compact
    // widths, so multi-select toggles dispatch the Ctrl+click on the card.
    const ctrlClick = (index: number) => posters.nth(index).dispatchEvent("click", { ctrlKey: true });
    await ctrlClick(1);
    xs.push((await readRail()).x);
    await expect(page.locator(".mp-work-poster-card[aria-selected='true']")).toHaveCount(2);
    await ctrlClick(1);
    await ctrlClick(0);
    await expect(page.locator(".mp-work-poster-card[aria-selected='true']")).toHaveCount(0);
    xs.push((await readRail()).x);

    // The 刮削全部未刮削 slot fills without moving the segment bar.
    await expect(page.getByRole("button", { name: "刮削全部未刮削" })).toBeVisible();
    xs.push((await readRail()).x);
    for (const x of xs) expect(Math.abs(x - xs[0]!)).toBeLessThanOrEqual(0.5);
  });
}

// LC-13: at 1426 px (the default window minus its frame) the empty selection slot covered the menu button.
test("lur2_r11_header_rail_stable sweep: every header control reacts from 980 to 1500", async ({ page }) => {
  test.setTimeout(120_000);
  await setupLibrary(page, 1440);
  const segments = page.locator(".mp-library-sticky .mp-segmented");
  for (const name of ["演员", "系列", "厂商", "标签", "片单", "作品"]) {
    await page.setViewportSize({ width: 1440, height: 900 });
    await segments.getByRole("button", { name, exact: true }).click();
    await expect(segments.locator("button[aria-pressed='true']")).toHaveText(name);
    await expectCleanSweep(page, `segment ${name}`);
  }
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.locator(".mp-work-poster-wall button.mp-work-poster").first().click();
  await expect(page.locator(".mp-work-poster-card[aria-selected='true']")).toHaveCount(1);
  await expectCleanSweep(page, "one work selected");
});

for (const width of [1440, 1426, 1180, 980]) {
  test(`LC-13 a click on the centre of the manage button opens its menu at ${width}`, async ({ page }) => {
    await setupLibrary(page, width);
    await page.screenshot({
      path: path.resolve(import.meta.dirname, `../../dist/playwright/lc15/library-header-${width}.png`), animations: "disabled",
    });
    const box = await page.getByRole("button", { name: "管理影库文件夹", exact: true }).boundingBox();
    await page.mouse.click(box!.x + box!.width / 2, box!.y + box!.height / 2);
    await expect(page.getByRole("menu")).toBeVisible();
  });
}

for (const width of [1440, 980]) {
  test(`lur2_10_tag_click_no_header_shift at ${width}`, async ({ page }) => {
    await setupLibrary(page, width);
    await openWorkFromWall(page);
    // R12 samples the sticky block only; keep the panel's own scroll at 0 and
    // fire the click without Playwright scrolling, so the sample is not moved
    // by the click's scroll-into-view.
    await page.getByTestId("library-content-panel").evaluate((node) => { node.scrollTop = 0; });
    const tag = page.locator(".mp-lib-tag-name").first();
    const { before, frames } = await sampleAfterSwitch(page, async () => {
      await tag.evaluate((node) => (node as HTMLElement).click());
    });
    await expect(page.locator(".mp-lib-entity-header h1")).toBeVisible();
    await expect(page.getByRole("navigation", { name: "面包屑" })).toContainText("标签");
    for (const frame of frames) {
      expectSameBoxes(frame.title, before.title);
      expectSameBoxes(frame.segments, before.segments);
      // LC-91: a page with a path has no line of counts.
      expect(frame.meta).toBeNull();
    }
  });

  test(`lur2_10_segment_switch_no_header_shift at ${width}`, async ({ page }) => {
    await setupLibrary(page, width);
    const steps = ["演员", "系列", "作品", "标签"] as const;
    for (const name of steps) {
      const { before, frames } = await sampleAfterSwitch(page, async () => {
        await page.locator(".mp-library-sticky .mp-segmented").getByRole("button", { name, exact: true }).click();
      });
      for (const frame of frames) {
        expectSameBoxes(frame.title, before.title);
        expectSameBoxes(frame.segments, before.segments);
        expectSameBoxes(frame.meta, before.meta);
      }
    }
  });
}
