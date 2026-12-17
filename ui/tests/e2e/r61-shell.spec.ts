import { expect, test } from "@playwright/test";
import { mkdirSync } from "node:fs";
import path from "node:path";

const widths = [1440, 980] as const;

async function openFiles(page: import("@playwright/test").Page, width: number, scenario = "m7a") {
  await page.setViewportSize({ width, height: 900 });
  await page.goto(`/?scenario=${scenario}&chrome=hidden&delayMs=0`);
  await page.evaluate(() => window.localStorage.clear());
  await page.reload();
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
}

for (const width of widths) {
  test(`R61 shell geometry at ${width}px`, async ({ page }) => {
    await openFiles(page, width);
    const metrics = await page.evaluate(() => {
      const toolbar = document.querySelector<HTMLElement>(".mp-toolbar")!;
      const card = document.querySelector<HTMLElement>(".mp-file-card, .mp-file-row")!;
      const input = document.querySelector<HTMLInputElement>(".mp-search-field-input")!;
      const field = document.querySelector<HTMLElement>(".mp-search-field")!;
      const toolbarStyle = getComputedStyle(toolbar);
      const inputStyle = getComputedStyle(input);
      const fieldStyle = getComputedStyle(field);
      const toolbarRect = toolbar.getBoundingClientRect();
      const cardAtTop = card.getBoundingClientRect().top;
      const fieldRect = field.getBoundingClientRect();
      const inputRect = input.getBoundingClientRect();
      return {
        borderTop: toolbarStyle.borderTopWidth,
        shadow: toolbarStyle.boxShadow,
        toolbarBottom: toolbarRect.bottom,
        cardAtTop,
        inputBackground: inputStyle.backgroundColor,
        inputRightGap: fieldRect.right - Number.parseFloat(fieldStyle.paddingRight) - inputRect.right,
      };
    });
    expect(metrics.borderTop).toBe("0px");
    expect(metrics.shadow).not.toContain("inset 0px 1px");
    expect(metrics.cardAtTop).toBeGreaterThanOrEqual(metrics.toolbarBottom);
    expect(Math.abs(metrics.inputRightGap)).toBeLessThanOrEqual(2);
    expect(metrics.inputBackground).toBe("rgba(0, 0, 0, 0)");

    await openFiles(page, width, "large-folder");
    const scroll = page.getByTestId("content-scroll");
    // UI-R62 A8 (2026-11-30): on Files the scroller starts at the fixed title row's lower edge.
    await expect.poll(async () => scroll.evaluate((element) => Math.abs(element.getBoundingClientRect().top
      - document.querySelector<HTMLElement>(".mp-content-title-row")!.getBoundingClientRect().bottom))).toBeLessThanOrEqual(1);
    await scroll.evaluate((element) => { element.scrollTop = 300; });
    await expect.poll(async () => scroll.evaluate((element) => element.scrollTop)).toBeGreaterThan(0);
    const scrolled = await page.evaluate(() => {
      const toolbar = document.querySelector<HTMLElement>(".mp-toolbar")!;
      const card = document.querySelector<HTMLElement>(".mp-file-card, .mp-file-row")!;
      return { toolbarBottom: toolbar.getBoundingClientRect().bottom, cardTop: card.getBoundingClientRect().top };
    });
    expect(scrolled.cardTop).toBeLessThan(scrolled.toolbarBottom);
    // Live regression (user, 2026-11-29): the visible scroll-edge layer must stay behind the
    // toolbar, so the lower edge of every toolbar control is still the control itself.
    // (elementFromPoint skips the pointer-events:none edge layer, so compare effective stacking
    // order: the edge sits in .mp-scroll-wrap, a sibling of the toolbar; if the wrap does not form
    // a stacking context, the edge's own z-index competes with the toolbar's.)
    await expect(page.locator(".mp-scroll-edge--visible")).toHaveCount(1);
    const layers = await page.evaluate(() => {
      const edge = document.querySelector<HTMLElement>(".mp-scroll-edge")!;
      const wrap = document.querySelector<HTMLElement>(".mp-scroll-wrap")!;
      const bar = document.querySelector<HTMLElement>(".mp-toolbar")!;
      const e = edge.getBoundingClientRect();
      const b = bar.getBoundingClientRect();
      const wrapZ = getComputedStyle(wrap).zIndex;
      return {
        overlaps: e.top < b.bottom && e.bottom > b.top,
        siblings: wrap.parentElement === bar.parentElement,
        effectiveEdgeZ: Number(wrapZ === "auto" ? getComputedStyle(edge).zIndex : wrapZ),
        barZ: Number(getComputedStyle(bar).zIndex),
      };
    });
    expect(layers.siblings).toBe(true);
    if (layers.overlaps) expect(layers.effectiveEdgeZ).toBeLessThan(layers.barZ);
  });
}

test("R61 sidebar blur previews from the appearance slider", async ({ page }) => {
  await openFiles(page, 1440, "m7b");
  await page.getByRole("button", { name: "设置" }).click();
  await page.getByRole("button", { name: "外观" }).click();
  const sidebar = page.locator(".mp-sidebar");
  const before = await sidebar.evaluate((element) => getComputedStyle(element).backdropFilter);
  const slider = page.getByRole("slider", { name: "侧栏模糊度" });
  await slider.fill("8");
  const after = await sidebar.evaluate((element) => getComputedStyle(element).backdropFilter);
  expect(after).not.toBe(before);
  expect(after).toContain("8px");
});

test("R61 captures requested shell evidence", async ({ page }) => {
  const output = "C:/Users/guany/Desktop/MyPikPak/.local/executor-logs/r61-shell-shots";
  mkdirSync(output, { recursive: true });
  for (const width of widths) {
    await openFiles(page, width, "large-folder");
    await page.screenshot({ path: path.join(output, `files-${width}-top.png`) });
    await page.getByTestId("content-scroll").evaluate((element) => { element.scrollTop = 300; });
    await page.screenshot({ path: path.join(output, `files-${width}-scroll-300.png`) });

    await openFiles(page, width, "m7b");
    await page.getByRole("button", { name: "我的分享" }).click();
    await expect(page.getByRole("heading", { name: "我的分享", exact: true })).toBeVisible();
    await page.screenshot({ path: path.join(output, `shares-${width}.png`) });
  }
  await openFiles(page, 1440, "m7b");
  await page.getByRole("button", { name: "设置" }).click();
  await expect(page.getByRole("dialog", { name: "设置" })).toBeVisible();
  await page.screenshot({ path: path.join(output, "settings-1440.png") });
  await page.setViewportSize({ width: 980, height: 900 });
  await page.screenshot({ path: path.join(output, "settings-980.png") });
});

test("R17 feedback live region never adds document height", async ({ page }) => {
  await page.setViewportSize({ width: 980, height: 900 });
  await page.goto("/?scenario=m7a&chrome=hidden&delayMs=0");
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
  const metrics = await page.evaluate(() => {
    const live = document.querySelector(".mp-sr-only[aria-live='polite']") as HTMLElement | null;
    return {
      scrollHeight: document.documentElement.scrollHeight,
      innerHeight: window.innerHeight,
      hasLiveRegion: live !== null,
    };
  });
  expect(metrics.hasLiveRegion).toBe(true);
  expect(metrics.scrollHeight).toBe(metrics.innerHeight);
});
