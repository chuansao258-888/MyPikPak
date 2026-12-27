import { expect, test, type Locator, type Page } from "@playwright/test";
import { openLibraryImport } from "./helpers/library";
import { beginShare, openM6 } from "./m6-helpers";

async function geometry(page: Page, menu: Locator, items: Locator) {
  expect(await items.count()).toBeGreaterThanOrEqual(2);
  const bounds = (await menu.boundingBox())!;
  expect(bounds.x).toBeGreaterThanOrEqual(0);
  expect(bounds.y).toBeGreaterThanOrEqual(0);
  expect(bounds.x + bounds.width).toBeLessThanOrEqual(page.viewportSize()!.width);
  expect(bounds.y + bounds.height).toBeLessThanOrEqual(page.viewportSize()!.height);
  const boxes = await items.evaluateAll((nodes) => nodes.map((node) => {
    const box = node.getBoundingClientRect();
    const text = Array.from(node.querySelectorAll("span")).map((span) => span.getBoundingClientRect());
    return { top: box.top, bottom: box.bottom, text: text.map((rect) => ({ top: rect.top, bottom: rect.bottom })) };
  }));
  for (let index = 1; index < boxes.length; index += 1) expect(boxes[index - 1]!.bottom).toBeLessThanOrEqual(boxes[index]!.top + 1);
  for (const box of boxes) for (const text of box.text) {
    expect(text.top).toBeGreaterThanOrEqual(box.top - 1);
    expect(text.bottom).toBeLessThanOrEqual(box.bottom + 1);
  }
}

async function candidates(page: Page) {
  const menu = page.locator(".mp-candidate-menu");
  await expect(menu.getByText(/示例厂商 A/)).toBeVisible();
  await expect(menu.getByText(/示例厂商 B/)).toBeVisible();
  await geometry(page, menu, menu.getByRole("menuitem"));
  if (process.env.LC84_SHOTS) await page.screenshot({ path: `${process.env.LC84_SHOTS}/${test.info().title}.png` });
}

for (const width of [1440, 980]) {
  test(`lc84_page_candidates_${width}`, async ({ page }) => {
    await page.setViewportSize({ width, height: width === 980 ? 720 : 900 });
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/?scenario=library&scrape=waiting&chrome=hidden&delayMs=0");
    await page.getByRole("button", { name: "使用 Google 登录" }).click();
    await page.getByRole("navigation").getByRole("button", { name: /^传输/ }).click();
    await page.locator(".mp-transfer-scope").getByRole("button", { name: "刮削", exact: true }).click();
    await page.getByRole("button", { name: /^待选 [1-9]/ }).click();
    await page.getByRole("button", { name: "选择作品" }).first().click();
    await candidates(page);
  });
  test(`lc84_panel_candidates_${width}`, async ({ page }) => {
    await page.setViewportSize({ width, height: width === 980 ? 720 : 900 });
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/?scenario=library&chrome=hidden&delayMs=0");
    await page.getByRole("button", { name: "使用 Google 登录" }).click();
    await page.getByRole("navigation").getByRole("button", { name: "影库", exact: true }).click();
    await openLibraryImport(page, width);
    const dialog = page.getByRole("dialog", { name: "导入到影库" });
    await dialog.getByRole("button", { name: "选择 影库示例 A" }).click();
    await dialog.getByRole("button", { name: "导入", exact: true }).click();
    const posters = page.locator(".mp-work-poster-wall button.mp-work-poster");
    await posters.first().click();
    await page.locator('.mp-selection-bar[data-open="true"]').getByRole("button", { name: "刮削" }).click();
    const panel = page.getByRole("complementary", { name: "刮削预览" });
    await expect(panel.getByText("匹配", { exact: true })).toBeVisible();
    await panel.getByRole("button", { name: "取消" }).click();
    await posters.nth(1).click();
    await page.locator('.mp-selection-bar[data-open="true"]').getByRole("button", { name: "刮削" }).click();
    const button = panel.getByRole("button", { name: "选择作品" });
    const [own, badge] = [(await button.boundingBox())!, (await panel.getByText("待选", { exact: true }).boundingBox())!];
    expect(Math.abs(own.x - badge.x), "the button starts where the texts start").toBeLessThanOrEqual(1);
    expect(own.y - (badge.y + badge.height), "room above the button").toBeGreaterThanOrEqual(8);
    await button.click();
    await candidates(page);
  });
  test(`lc84_select_options_${width}`, async ({ page }) => {
    await openM6(page);
    await page.setViewportSize({ width, height: width === 980 ? 720 : 900 });
    await page.emulateMedia({ reducedMotion: "reduce" });
    const dialog = await beginShare(page);
    await dialog.getByRole("combobox", { name: "有效期" }).click();
    const list = page.locator(".mp-select-list");
    const options = list.getByRole("option");
    await options.first().locator("span").evaluate((node) => { node.textContent = "很长的示例名称和普通文字".repeat(30); });
    const count = await options.count();
    expect(count).toBeGreaterThanOrEqual(2);
    await geometry(page, list, options);
  });
}
