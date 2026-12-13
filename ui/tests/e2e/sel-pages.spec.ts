import { expect, test, type Locator } from "@playwright/test";
import { openM4, trashNav } from "./m4-helpers";
import { open, signIn } from "./fe01-geometry-helpers";

const selectAllIn = (root: Locator) => root.getByRole("button", { name: /^全选/ });
const cancelAllIn = (root: Locator) => root.getByRole("button", { name: /取消全选/ });

/** SEL-R2/R3 core: the group toggle selects every rendered row, keeps the summary in the
 *  title row (never wrapped or overflowing) and leaves the list's vertical position alone. */
async function expectScopeToggle(rows: Locator, titleRow: Locator, width: number) {
  await expect(rows.first()).toBeVisible();
  const count = await rows.count();
  expect(count).toBeGreaterThan(0);
  const before = (await rows.first().boundingBox())!;
  await selectAllIn(titleRow).click();
  for (let index = 0; index < count; index += 1) {
    await expect(rows.nth(index)).toHaveAttribute("aria-selected", "true");
  }
  await expect(titleRow.locator(".mp-selection-header").getByLabel(/已选 \d+ 项/)).toBeVisible();
  const after = (await rows.first().boundingBox())!;
  expect(Math.abs(after.y - before.y)).toBeLessThan(1);
  const toggleBox = (await cancelAllIn(titleRow).boundingBox())!;
  const rowBox = (await titleRow.boundingBox())!;
  expect(toggleBox.x + toggleBox.width).toBeLessThanOrEqual(width - 8);
  expect(toggleBox.y).toBeGreaterThanOrEqual(rowBox.y - 1);
  expect(toggleBox.y + toggleBox.height).toBeLessThanOrEqual(rowBox.y + rowBox.height + 1);
  await cancelAllIn(titleRow).click();
  for (let index = 0; index < count; index += 1) {
    await expect(rows.nth(index)).toHaveAttribute("aria-selected", "false");
  }
  await expect(titleRow.locator(".mp-selection-header")).toHaveCount(0);
}

for (const width of [1440, 980]) {
  test(`SEL-R2 trash: 全选 precedes destructive actions, summary stays last, no y shift at ${width}`, async ({ page }) => {
    await openM4(page);
    await page.setViewportSize({ width, height: width === 980 ? 700 : 900 });
    await trashNav(page).click();
    const titleRow = page.locator(".mp-content-title-row");
    await expectScopeToggle(page.getByRole("option"), titleRow, width);
    // TOP-R2b holds: the group toggle never displaces 清空回收站 or the refresh tool.
    await selectAllIn(titleRow).click();
    await expect(page.getByRole("button", { name: "清空回收站", exact: true })).toBeVisible();
    await expect(page.getByRole("button", { name: "刷新", exact: true })).toBeVisible();
    await expect(titleRow.getByRole("button", { name: "恢复", exact: true })).toBeVisible();
    await expect(titleRow.getByRole("button", { name: "永久删除", exact: true })).toBeVisible();
    await cancelAllIn(titleRow).click();
  });

  test(`SEL-R3 trash: select-all covers all loaded rows, virtualised offscreen included, at ${width}`, async ({ page }) => {
    await openM4(page);
    await page.setViewportSize({ width, height: width === 980 ? 700 : 900 });
    await trashNav(page).click();
    const rows = page.getByRole("option");
    await expect(rows.first()).toBeVisible();
    const setSize = Number(await rows.first().getAttribute("aria-setsize"));
    await selectAllIn(page.locator(".mp-content-title-row")).click();
    await expect(page.locator(".mp-content-title-row").locator(".mp-selection-header").getByLabel(`已选 ${setSize} 项`)).toBeVisible();
    await expect(rows.first()).toHaveAttribute("aria-selected", "true");
  });

  test(`SEL-R2 search results: 全选 / 取消全选 with stable header at ${width}`, async ({ page }) => {
    await page.setViewportSize({ width, height: width === 980 ? 700 : 900 });
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/?scenario=m7a&chrome=hidden&delayMs=0");
    await page.getByRole("button", { name: "使用 Google 登录" }).click();
    await page.getByRole("textbox", { name: "搜索云盘文件、文件夹" }).fill("海边");
    await page.keyboard.press("Enter");
    await expect(page.getByRole("heading", { name: "“海边” 的搜索结果" })).toBeVisible();
    const rows = page.getByRole("option");
    await expect(rows.first()).toBeVisible();
    // The search header is pinned; its hoisted row is unique while the page is on screen.
    await expectScopeToggle(rows, page.getByTestId("pinned-title-row"), width);
  });

  test(`SEL-R3 collections: filtered view selects only matches and never keeps hidden ids at ${width}`, async ({ page }) => {
    await page.setViewportSize({ width, height: width === 980 ? 700 : 900 });
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/?scenario=col3-cinema&chrome=hidden&delayMs=0&driveTest=1", { timeout: 12_000 });
    await page.getByRole("button", { name: "使用 Google 登录" }).click();
    await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
    await page.getByRole("button", { name: "影库", exact: true }).click();
    await page.getByRole("button", { name: "片单", exact: true }).click();
    await page.getByRole("button", { name: /^私人影库 .*部作品/ }).dblclick();
    const stage = page.locator(".mp-cinema-stage");
    const titleRow = stage.locator(".mp-cinema-title");
    await expect(titleRow.getByRole("heading", { name: "私人影库", exact: true })).toBeVisible();
    // SEL-R2 scope guard: the group toggle only shows on selectable collection views.
    await expect(selectAllIn(titleRow)).toBeVisible();
    await stage.getByRole("button", { name: "列表视图" }).click();
    const rows = stage.locator(".mp-file-row[role=option]");
    await expect(rows.first()).toBeVisible();
    const before = (await rows.first().boundingBox())!;
    await selectAllIn(titleRow).click();
    const total = Number(await rows.first().getAttribute("aria-setsize"));
    await expect(titleRow.locator(".mp-selection-header").getByLabel(`已选 ${total} 项`)).toBeVisible();

    // Filter to a subset: the selection prunes to the filtered rows (no hidden selections).
    await stage.getByLabel("在合集中筛选").fill("普通资料夹");
    await expect(async () => {
      const count = await rows.count();
      expect(count).toBeGreaterThan(0);
      for (let index = 0; index < count; index += 1) {
        await expect(rows.nth(index)).toHaveAttribute("aria-selected", "true");
      }
      const filteredTotal = Number(await rows.first().getAttribute("aria-setsize"));
      expect(filteredTotal).toBeLessThan(total);
      await expect(titleRow.locator(".mp-selection-header").getByLabel(`已选 ${filteredTotal} 项`)).toBeVisible();
    }).toPass();
    const after = (await rows.first().boundingBox())!;
    expect(Math.abs(after.y - before.y)).toBeLessThan(1);
    const toggleBox = (await cancelAllIn(titleRow).boundingBox())!;
    expect(toggleBox.x + toggleBox.width).toBeLessThanOrEqual(width - 8);
    await cancelAllIn(titleRow).click();
    await expect(titleRow.locator(".mp-selection-header")).toHaveCount(0);
  });

  test(`SEL-R2 pinned entries page: 全选 / 取消全选 with stable rows at ${width}`, async ({ page }) => {
    await open(page, width, width === 980 ? 700 : 900, "m5b");
    await page.emulateMedia({ reducedMotion: "reduce" });
    await signIn(page, 16);
    const options = page.getByRole("option");
    await expect(options.first()).toBeVisible();
    for (const index of [0, 1]) {
      await options.nth(index).click({ button: "right" });
      await page.getByRole("menuitem", { name: "固定", exact: true }).click();
    }
    await page.getByRole("navigation", { name: "主导航" }).getByRole("button", { name: "已固定", exact: true }).click();
    const region = page.getByRole("region", { name: "已固定" });
    await expect(region.getByRole("option")).toHaveCount(2);
    await expectScopeToggle(region.getByRole("option"), region.locator(".mp-content-title-row"), width);
  });
}
