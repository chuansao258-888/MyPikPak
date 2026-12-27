import { expect, test, type Locator, type Page } from "@playwright/test";
import { openLibraryImport } from "./helpers/library";
import { shoot } from "./helpers/lc15-pages";
import { beginShare, openM6 } from "./m6-helpers";

interface Box {
  left: number;
  top: number;
  right: number;
  bottom: number;
  width: number;
  height: number;
}

const contained = (inner: Box, outer: Box) => inner.left >= outer.left - 1
  && inner.top >= outer.top - 1
  && inner.right <= outer.right + 1
  && inner.bottom <= outer.bottom + 1;

const overlaps = (left: Box, right: Box) => left.left < right.right - 1
  && right.left < left.right - 1
  && left.top < right.bottom - 1
  && right.top < left.bottom - 1;

async function listGeometry(items: Locator) {
  expect(await items.count()).toBeGreaterThanOrEqual(2);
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

async function dialogGeometry(page: Page, dialog: Locator) {
  const bounds = (await dialog.boundingBox())!;
  const viewport = page.viewportSize()!;
  const outer: Box = {
    left: 0, top: 0, right: viewport.width, bottom: viewport.height, width: viewport.width, height: viewport.height,
  };
  const panel: Box = { ...bounds, left: bounds.x, top: bounds.y, right: bounds.x + bounds.width, bottom: bounds.y + bounds.height };
  expect(contained(panel, outer)).toBe(true);
  const layout = await dialog.evaluate((node) => {
    const box = (element: Element): Box => {
      const rect = element.getBoundingClientRect();
      return { left: rect.left, top: rect.top, right: rect.right, bottom: rect.bottom, width: rect.width, height: rect.height };
    };
    const card = (element: Element) => {
      const facts = element.querySelector(".mp-candidate-facts");
      const near = element.querySelector(".mp-candidate-near");
      return {
        card: box(element),
        cover: box(element.querySelector(".mp-candidate-cover")!),
        copy: box(element.querySelector(".mp-candidate-copy")!),
        title: box(element.querySelector(".mp-candidate-title")!),
        facts: facts ? box(facts) : null,
        near: near ? box(near) : null,
      };
    };
    const footer = node.querySelector(".mp-dialog-footer")!;
    const mine = node.querySelector(".mp-candidate-mine")!;
    return {
      cards: Array.from(node.querySelectorAll('[role="radio"]')).map(card),
      mine: box(mine),
      footer: box(footer),
      buttons: Array.from(footer.querySelectorAll("button")).map(box),
    };
  });

  expect(layout.cards).toHaveLength(2);
  for (const item of layout.cards) {
    expect(contained(item.card, panel)).toBe(true);
    for (const child of [item.cover, item.copy, item.title, item.facts, item.near]) {
      if (child) expect(contained(child, item.card)).toBe(true);
    }
    expect(item.cover.right).toBeLessThanOrEqual(item.copy.left + 1);
    expect(item.title.bottom).toBeLessThanOrEqual((item.facts ?? item.near ?? item.copy).top + 1);
    if (item.facts && item.near) expect(item.facts.bottom).toBeLessThanOrEqual(item.near.top + 1);
  }
  expect(layout.mine.bottom).toBeLessThanOrEqual(layout.cards[0]!.card.top + 1);
  expect(layout.cards[0]!.card.bottom).toBeLessThanOrEqual(layout.cards[1]!.card.top + 1);
  expect(layout.cards[1]!.card.bottom).toBeLessThanOrEqual(layout.footer.top + 1);
  expect(layout.buttons).toHaveLength(3);
  for (const button of layout.buttons) expect(contained(button, layout.footer)).toBe(true);
  for (let left = 0; left < layout.buttons.length; left += 1) {
    for (let right = left + 1; right < layout.buttons.length; right += 1) {
      expect(overlaps(layout.buttons[left]!, layout.buttons[right]!)).toBe(false);
    }
  }
}

async function candidates(page: Page, shot: string) {
  const dialog = page.getByRole("dialog", { name: /有 2 部作品，选哪部？/ });
  await expect(dialog.getByText(/厂商 A/)).toBeVisible();
  await expect(dialog.getByText(/厂商 B/)).toBeVisible();
  await expect(dialog.getByText("本片时长：121 分钟")).toBeVisible();
  await expect(dialog.getByText("时长最接近")).toBeVisible();
  await dialogGeometry(page, dialog);

  const titles = await dialog.locator(".mp-candidate-title").evaluateAll((nodes) => nodes.map((node) => {
    const rect = node.getBoundingClientRect();
    const style = getComputedStyle(node) as CSSStyleDeclaration & { webkitLineClamp: string };
    return {
      text: node.textContent ?? "",
      title: node.getAttribute("title"),
      clamp: style.webkitLineClamp,
      whiteSpace: style.whiteSpace,
      height: rect.height,
      lineHeight: Number.parseFloat(style.lineHeight),
      clipped: node.scrollHeight > node.clientHeight + 1,
    };
  }));
  const long = titles.find((title) => title.text.includes("这是一段用于展示长名称"));
  expect(long).toBeDefined();
  expect(long!.clamp).toBe("2");
  expect(long!.whiteSpace).toBe("normal");
  expect(long!.title).toBe(long!.text);
  expect(long!.height).toBeGreaterThan(long!.lineHeight);
  expect(long!.height).toBeLessThanOrEqual(long!.lineHeight * 2 + 1);
  expect(long!.clipped).toBe(true);

  const covers = dialog.locator(".mp-candidate-cover");
  await expect(covers).toHaveCount(2);
  await expect.poll(() => covers.first().locator("img").getAttribute("src")).toMatch(/^data:image\/svg\+xml/);
  await expect(covers.first()).toHaveAttribute("data-thumb-state", "loaded");
  await expect(covers.nth(1)).toHaveAttribute("data-thumb-state", "fallback");
  await shoot(page, shot);
}

for (const width of [1440, 980]) {
  const height = width === 980 ? 720 : 900;
  test(`lc84_page_candidates_${width}`, async ({ page }) => {
    await page.setViewportSize({ width, height });
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/?scenario=library&scrape=waiting&chrome=hidden&delayMs=0");
    await page.getByRole("button", { name: "使用 Google 登录" }).click();
    await page.getByRole("navigation").getByRole("button", { name: /^传输/ }).click();
    await page.locator(".mp-transfer-scope").getByRole("button", { name: "刮削", exact: true }).click();
    await page.getByRole("button", { name: /^待选 [1-9]/ }).click();
    const choose = page.getByRole("button", { name: "选择作品" }).first();
    await expect(choose).toHaveAttribute("aria-haspopup", "dialog");
    await expect(choose.locator('[data-icon="chevron-down"]')).toHaveCount(0);
    await choose.click();
    await candidates(page, `lc84-page-candidates-${width}.png`);
  });

  test(`lc84_panel_candidates_${width}`, async ({ page }) => {
    await page.setViewportSize({ width, height });
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/?scenario=library&chrome=hidden&delayMs=0");
    await page.getByRole("button", { name: "使用 Google 登录" }).click();
    await page.getByRole("navigation").getByRole("button", { name: "影库", exact: true }).click();
    await openLibraryImport(page, width);
    const importDialog = page.getByRole("dialog", { name: "导入到影库" });
    await importDialog.getByRole("button", { name: "选择 影库示例 A" }).click();
    await importDialog.getByRole("button", { name: "导入", exact: true }).click();
    const posters = page.locator(".mp-work-poster-wall button.mp-work-poster");
    await posters.first().click();
    await page.locator('.mp-selection-bar[data-open="true"]').getByRole("button", { name: "刮削" }).click();
    const panel = page.getByRole("complementary", { name: "刮削预览" });
    await expect(panel.getByText("匹配", { exact: true })).toBeVisible();
    await panel.getByRole("button", { name: "取消" }).click();
    await posters.nth(1).click();
    await page.locator('.mp-selection-bar[data-open="true"]').getByRole("button", { name: "刮削" }).click();
    const button = panel.getByRole("button", { name: "选择作品" });
    await expect(button).toHaveAttribute("aria-haspopup", "dialog");
    await expect(button.locator('[data-icon="chevron-down"]')).toHaveCount(0);
    const [own, badge] = [(await button.boundingBox())!, (await panel.getByText("待选", { exact: true }).boundingBox())!];
    expect(Math.abs(own.x - badge.x), "the button starts where the texts start").toBeLessThanOrEqual(1);
    expect(own.y - (badge.y + badge.height), "room above the button").toBeGreaterThanOrEqual(8);
    await button.click();
    await candidates(page, `lc84-panel-candidates-${width}.png`);
  });

  test(`lc84_select_options_${width}`, async ({ page }) => {
    await openM6(page);
    await page.setViewportSize({ width, height });
    await page.emulateMedia({ reducedMotion: "reduce" });
    const dialog = await beginShare(page);
    await dialog.getByRole("combobox", { name: "有效期" }).click();
    const options = page.locator(".mp-select-list").getByRole("option");
    await options.first().locator("span").evaluate((node) => { node.textContent = "很长的示例名称和普通文字".repeat(30); });
    await listGeometry(options);
  });
}
