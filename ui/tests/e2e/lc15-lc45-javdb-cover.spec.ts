import fs from "node:fs";
import path from "node:path";
import { expect, test, type Page } from "@playwright/test";
import { openLibraryImport, revealInScrapeList } from "./helpers/library";

// UI-19: this round's screenshots keep the app's own scrollbars visible.
test.use({
  locale: "zh-CN",
  timezoneId: "Asia/Singapore",
  deviceScaleFactor: 1,
  launchOptions: { ignoreDefaultArgs: ["--hide-scrollbars"] },
});

const SHOTS_DIR = process.env.LC15_SHOTS_DIR || path.resolve(import.meta.dirname, "../../../.local/runs/lc15/shots-r8");
const VIEWPORTS = [
  { width: 1440, height: 900 },
  { width: 980, height: 720 },
] as const;

test.beforeAll(() => {
  fs.mkdirSync(SHOTS_DIR, { recursive: true });
});

async function openScrapePreview(page: Page, width: number, height: number, extra = ""): Promise<void> {
  await page.setViewportSize({ width, height });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto(`/?scenario=library&chrome=hidden&delayMs=0${extra}`, { timeout: 15_000 });
  await page.getByRole("button", { name: "使用 Google 登录", exact: true }).click();
  await page.getByRole("button", { name: "影库", exact: true }).click();
  await openLibraryImport(page, width);
  const dialog = page.getByRole("dialog", { name: "导入到影库" });
  for (const name of ["A", "B"]) await dialog.getByRole("button", { name: `选择 影库示例 ${name}` }).click();
  await dialog.getByRole("button", { name: "导入", exact: true }).click();
  await expect(page.locator(".mp-work-poster-card").first()).toBeVisible();
  await page.getByRole("button", { name: "刮削全部未刮削", exact: true }).click();
  const panel = page.getByRole("complementary", { name: "刮削预览" });
  await expect(panel.getByText("6 / 6")).toBeVisible();
  return;
}

for (const { width, height } of VIEWPORTS) {
  test(`COV-2 marked and unreachable covers in the preview at ${width}x${height}`, async ({ page }) => {
    test.setTimeout(60_000);
    await openScrapePreview(page, width, height, "&scrapeLastCovers=1");
    const panel = page.getByRole("complementary", { name: "刮削预览" });
    const marked = panel.locator('.mp-scrape-badge[data-cover-source="jav_db_marked"]');
    await revealInScrapeList(panel, marked);
    await expect(marked).toHaveText("JavDB 封面 · 带水印");
    const unreachable = panel.getByText("稍后重新刮削可以再试", { exact: true });
    await revealInScrapeList(panel, unreachable);
    await expect(unreachable).toBeVisible();
    // Badges and the reason stay inside their row; the reason may wrap, a badge never does.
    const wide = await panel.locator(".mp-scrape-status > *").evaluateAll((nodes) => nodes.filter((node) => {
      const row = node.closest("li")!.getBoundingClientRect(); const box = node.getBoundingClientRect();
      return box.right > row.right + 0.5 || (node.classList.contains("mp-scrape-badge") && box.height > 26);
    }).map((node) => node.textContent));
    expect(wide).toEqual([]);
    await page.screenshot({ path: path.join(SHOTS_DIR, `cov2-covers-${width}.png`), animations: "disabled" });
  });

  test(`LC-45 JavDB cover label in the preview at ${width}x${height}`, async ({ page }) => {
    test.setTimeout(60_000);
    await openScrapePreview(page, width, height);
    const panel = page.getByRole("complementary", { name: "刮削预览" });
    // LC-45: a matched candidate with a clean JavDB cover shows its source label before writing.
    const source = panel.locator('.mp-scrape-badge[data-cover-source="jav_db_clean"]');
    await revealInScrapeList(panel, source);
    await expect(source).toHaveText("JavDB 封面");
    const row = source.locator("xpath=ancestor::li");
    const matched = row.locator('.mp-scrape-badge[data-status="matched"]');
    await expect(matched).toHaveText("匹配");
    // U14: one badge, one geometry; both stand on one line and the source never breaks.
    const geometry = (node: Element) => { const css = getComputedStyle(node); return [css.height, css.fontSize, css.paddingLeft, css.paddingRight, css.borderRadius, css.borderTopWidth]; };
    expect(await source.evaluate(geometry)).toEqual(await matched.evaluate(geometry));
    expect((await source.boundingBox())!.y).toBe((await matched.boundingBox())!.y);
    const noCover = panel.getByText("无封面", { exact: true });
    await revealInScrapeList(panel, noCover);
    await expect(noCover).toBeVisible();
    await revealInScrapeList(panel, source);
    await page.waitForTimeout(200);
    await expect(source).toBeVisible();
    // UI-43: the library page never scrolls sideways, also with the scrape preview open.
    const wide = await page.locator(".mp-library-panel").evaluate((node) => node.scrollWidth <= node.clientWidth ? [] : [
      `page ${node.scrollWidth} > ${node.clientWidth}`,
      ...[...node.querySelectorAll("*")].filter((child) => child.getBoundingClientRect().right > node.getBoundingClientRect().left + node.clientWidth + 1)
        .slice(0, 12).map((child) => `${child.tagName}.${child.getAttribute("class")} ${Math.round(child.getBoundingClientRect().left)}-${Math.round(child.getBoundingClientRect().right)} ${getComputedStyle(child).position}`),
    ]);
    expect(wide).toEqual([]);
    await page.screenshot({ path: path.join(SHOTS_DIR, `lc45-javdb-cover-${width}.png`), animations: "disabled" });
  });
}
