import { expect, test, type Locator, type Page } from "@playwright/test";

const shots = "C:/Users/guany/AppData/Local/Temp/claude/s/391186380699/scratchpad";
const longName = "旅行照片非常长的文件夹名称".repeat(18);

async function checkHeader(page: Page, row: Locator, screenshotWidth?: number) {
  const title = row.locator(".mp-page-title");
  const controls = row.locator(".mp-content-title-group > .mp-page-title ~ *");
  const selection = row.locator(".mp-selection-header");
  await expect(selection).toBeVisible();
  await expect(selection).toHaveCSS("position", "fixed");
  const original = await title.textContent();
  await title.evaluate((node) => { node.textContent = "短文件夹"; });
  const current = await controls.evaluateAll((nodes) => nodes.map((node) => node.getBoundingClientRect().x));
  // Compare against the actual master declarations on the same DOM and viewport.
  await page.addStyleTag({ content: `.mp-content-title-group { flex: 1 1 auto !important; max-width: none !important; } .mp-page-title { flex: 0 1 auto !important; }` });
  const master = await controls.evaluateAll((nodes) => nodes.map((node) => node.getBoundingClientRect().x));
  await page.locator("style").last().evaluate((node) => node.remove());
  expect(current.length).toBeGreaterThan(0);
  current.forEach((x, i) => expect(Math.abs(x - master[i]!)).toBeLessThanOrEqual(1));
  const shortTitle = await title.boundingBox();
  const shortFirst = await controls.first().boundingBox();
  expect(Math.abs(shortFirst!.x - (shortTitle!.x + shortTitle!.width) - 12)).toBeLessThanOrEqual(1);
  if (screenshotWidth === 1440) await page.screenshot({ path: `${shots}/title-1440-short.png` });

  await title.evaluate((node, name) => { node.textContent = name; }, longName);
  const dimensions = await title.evaluate((node) => ({ scroll: node.scrollWidth, client: node.clientWidth }));
  expect(dimensions.scroll).toBeGreaterThan(dimensions.client);
  const titleBox = await title.boundingBox();
  const rowBox = await row.boundingBox();
  const selectionBox = await selection.boundingBox();
  const boxes = await controls.evaluateAll((nodes) => nodes.map((node) => {
    const r = node.getBoundingClientRect(); return { x: r.x, y: r.y, right: r.right, bottom: r.bottom };
  }));
  expect(Math.abs(boxes[0]!.x - (titleBox!.x + titleBox!.width) - 12)).toBeLessThanOrEqual(1);
  for (const box of boxes) {
    expect(box.x).toBeGreaterThanOrEqual(rowBox!.x - 1);
    expect(box.right).toBeLessThanOrEqual(rowBox!.x + rowBox!.width + 1);
    expect(box.right <= selectionBox!.x || box.x >= selectionBox!.x + selectionBox!.width || box.bottom <= selectionBox!.y || box.y >= selectionBox!.y + selectionBox!.height).toBe(true);
  }
  if (screenshotWidth) await page.screenshot({ path: `${shots}/title-${screenshotWidth}-after.png` });
  await title.evaluate((node, name) => { node.textContent = name; }, original);
}

for (const width of [1440, 980]) {
  test(`pinned files title at ${width}`, async ({ page }) => {
    await page.setViewportSize({ width, height: 390 });
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/?scenario=long-title&chrome=hidden&delayMs=0");
    await page.getByRole("button", { name: "使用 Google 登录" }).click();
    await page.getByRole("option", { name: /旅行照片非常长/ }).dblclick();
    const row = page.locator(".mp-content-title-row:visible");
    await expect(row.locator(".mp-page-title")).toHaveAttribute("title", longName);
    for (const mode of ["grid", "list"]) {
      if (mode === "list") await row.getByRole("button", { name: "列表视图" }).click();
      await page.getByRole("option").first().click();
      for (const scroll of [false, true]) {
        await page.getByTestId("content-scroll").evaluate((node, value) => { node.scrollTop = value ? node.scrollHeight : 0; }, scroll);
        await checkHeader(page, row, mode === "grid" && !scroll ? width : undefined);
      }
    }
  });

  test(`un-pinned trash title at ${width}`, async ({ page }) => {
    await page.setViewportSize({ width, height: 700 });
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/?scenario=m4-writes&chrome=hidden&delayMs=0");
    await page.getByRole("button", { name: "使用 Google 登录" }).click();
    await page.getByRole("navigation").getByRole("button", { name: "回收站", exact: true }).click();
    await page.getByRole("option").first().click();
    await checkHeader(page, page.locator(".mp-content-title-row:visible"));
  });
}

test("transfers retains its spaced header", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/?scenario=m5a-uploads&chrome=hidden&delayMs=0");
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await page.getByRole("navigation").getByRole("button", { name: "传输", exact: true }).click();
  const group = page.locator(".mp-transfers-page .mp-content-title-group");
  await expect(group).toBeVisible();
  await expect(group).toHaveCSS("justify-content", "space-between");
  await page.screenshot({ path: `${shots}/title-transfers-check.png` });
});
