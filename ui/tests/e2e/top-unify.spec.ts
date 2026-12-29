// TOP-1: title-row unification (TOP-R1..R7, TOP-R2b) — summary last, few-action pages show
// shared rectangle header buttons AND the icon-only capsule, history selection+delete,
// selecting never removes a page-level button.
import { expect, test, type Page } from "@playwright/test";
import { openM4, trashNav } from "./m4-helpers";
import { openM6, sharesNav } from "./m6-helpers";

async function summaryIsLastInTitleRow(page: Page) {
  return page.evaluate(() => {
    const summary = document.querySelector<HTMLElement>(".mp-selection-header");
    if (!summary) return false;
    const row = summary.closest(".mp-content-title-row, .mp-content-title-row--pinned");
    if (!row) return false;
    let node: Element | null = summary;
    while (node && node !== row) {
      if (node.nextElementSibling) return false;
      node = node.parentElement;
    }
    return true;
  });
}

async function openHistory(page: Page, width: number) {
  await page.setViewportSize({ width, height: width === 980 ? 700 : 900 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("/?scenario=history-list&chrome=hidden&delayMs=0");
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
  await page.getByRole("navigation").getByRole("button", { name: "播放历史", exact: true }).click();
  await expect(page.getByRole("heading", { name: "播放历史", exact: true })).toBeVisible();
}

for (const width of [1440, 980]) {
  test(`top_r1_r2_r3 trash: summary last, header actions appended after 清空, capsule present at ${width}px`, async ({ page }) => {
    await openM4(page);
    await page.setViewportSize({ width, height: width === 980 ? 700 : 900 });
    await trashNav(page).click();
    await page.getByRole("option").first().click();
    const titleRow = page.locator(".mp-content-title-row");
    await expect(titleRow.locator(".mp-selection-header").getByLabel("已选 1 项")).toBeVisible();
    expect(await summaryIsLastInTitleRow(page)).toBe(true);
    await expect(titleRow.getByRole("button", { name: "恢复", exact: true })).toBeVisible();
    await expect(titleRow.getByRole("button", { name: "永久删除", exact: true })).toBeVisible();
    await expect(titleRow.getByRole("button", { name: "永久删除", exact: true })).toHaveClass(/mp-btn--danger-tone/);
    // TOP-R2b: 清空回收站 stays visible while a selection exists.
    await expect(page.getByRole("button", { name: "清空回收站", exact: true })).toBeVisible();
    const bar = page.locator('.mp-selection-bar[data-open="true"]');
    await expect(bar.getByRole("button", { name: "恢复" })).toBeVisible();
    await expect(bar.getByRole("button", { name: "永久删除" })).toBeVisible();
    // capsule is icon-only, like 全部文件
    await expect(bar.locator("button:not(.mp-icon-button)")).toHaveCount(0);
  });

  test(`top_r1_r2_r3 shares: summary last, copy/revoke actions and capsule at ${width}px`, async ({ page }) => {
    await openM6(page);
    await page.setViewportSize({ width, height: width === 980 ? 700 : 900 });
    await sharesNav(page).click();
    const table = page.getByRole("table", { name: "分享列表" });
    await expect(table.getByRole("row").nth(1)).toBeVisible();
    await table.getByRole("row").nth(1).getByRole("checkbox").click();
    const titleRow = page.locator(".mp-content-title-row");
    await expect(titleRow.locator(".mp-selection-header").getByLabel("已选 1 项")).toBeVisible();
    expect(await summaryIsLastInTitleRow(page)).toBe(true);
    await expect(titleRow.getByRole("button", { name: "复制链接", exact: true })).toBeVisible();
    await expect(titleRow.getByRole("button", { name: "取消分享", exact: true })).toBeVisible();
    await expect(titleRow.getByRole("button", { name: "取消分享", exact: true })).toHaveClass(/mp-btn--danger-tone/);
    const bar = page.locator('.mp-selection-bar[data-open="true"]');
    await expect(bar.getByRole("button", { name: "复制链接" })).toBeVisible();
    await expect(bar.getByRole("button", { name: "取消分享" })).toBeVisible();
    await expect(bar.locator("button:not(.mp-icon-button)")).toHaveCount(0);
  });

  test(`top_r5_r7 history: select, delete two records, notice at ${width}px`, async ({ page }) => {
    await openHistory(page, width);
    const rows = page.locator(".mp-history-row");
    await expect(rows).toHaveCount(5);
    await rows.nth(0).click();
    await rows.nth(1).click({ modifiers: ["Control"] });
    const titleRow = page.locator(".mp-content-title-row");
    await expect(titleRow.locator(".mp-selection-header").getByLabel("已选 2 项")).toBeVisible();
    expect(await summaryIsLastInTitleRow(page)).toBe(true);
    await expect(rows.nth(0)).toHaveAttribute("aria-selected", "true");
    // TOP-R2b: the page-level action stays and the selection action is appended after it
    await expect(titleRow.getByRole("button", { name: "清除播放历史", exact: true })).toBeVisible();
    const deleteButton = titleRow.getByRole("button", { name: "删除记录", exact: true });
    await expect(deleteButton).toBeVisible();
    await expect(deleteButton).toHaveClass(/mp-header-action/);
    await expect(deleteButton).toHaveClass(/mp-btn--danger-tone/);
    const bar = page.locator('.mp-selection-bar[data-open="true"]');
    await expect(bar.getByRole("button", { name: "删除记录" })).toBeVisible();
    await expect(bar.locator("button:not(.mp-icon-button)")).toHaveCount(0);

    await deleteButton.click();
    const confirm = page.getByRole("dialog", { name: "删除 2 条播放记录？" });
    await expect(confirm.getByText("只删除记录，不会删除文件。")).toBeVisible();
    // CONS-R8 (CON-A-3): the confirm repeats the verb 删除记录.
    await confirm.getByRole("button", { name: "删除记录" }).click();
    await expect(rows).toHaveCount(3);
    await expect(page.getByText("已删除 2 条记录")).toBeVisible();
    await expect(page.locator(".mp-selection-header")).toHaveCount(0);
    // TOP-R2b: the page action stayed all along; the selection action is gone now
    await expect(titleRow.getByRole("button", { name: "清除播放历史", exact: true })).toBeVisible();
    await expect(titleRow.getByRole("button", { name: "删除记录", exact: true })).toHaveCount(0);
  });
}

// TOP-R2b: selecting never removes a page-level button; the title row keeps one line
// at 1440 and 980 with the summary's right edge flush with the content column.
async function headerActionGroupNames(page: Page): Promise<string[][]> {
  return page.evaluate(() => Array.from(document.querySelectorAll<HTMLElement>(".mp-content-title-row .mp-header-actions"))
    .map((group) => Array.from(group.querySelectorAll("button")).map((b) => (b.getAttribute("aria-label") ?? b.textContent ?? "").trim())));
}

async function expectTitleRowFitsOneLine(page: Page) {
  const metrics = await page.evaluate(() => {
    const row = document.querySelector<HTMLElement>(".mp-content-title-row")!;
    const end = row.querySelector<HTMLElement>(".mp-header-end");
    const summary = end?.querySelector<HTMLElement>(".mp-selection-header") ?? null;
    return {
      overflow: row.scrollWidth - row.clientWidth,
      endTops: end ? Array.from(end.children).map((c) => Math.round((c as HTMLElement).getBoundingClientRect().top)) : [],
      summaryRight: summary ? Math.round(summary.getBoundingClientRect().right) : null,
      rowRight: Math.round(row.getBoundingClientRect().right),
    };
  });
  expect(metrics.overflow, "no element may overflow the title row").toBeLessThanOrEqual(0);
  if (metrics.endTops.length > 1) {
    expect(new Set(metrics.endTops).size, "the header end group stays on one line").toBe(1);
  }
  if (metrics.summaryRight !== null) {
    expect(Math.abs(metrics.summaryRight - metrics.rowRight), "summary right edge flush with the content column").toBeLessThanOrEqual(1);
  }
}

for (const width of [1440, 980]) {
  test(`top_r2b trash: 清空回收站 set identical before/after selection at ${width}px`, async ({ page }) => {
    await openM4(page);
    await page.setViewportSize({ width, height: width === 980 ? 700 : 900 });
    await trashNav(page).click();
    // Pages render after navigation: poll instead of a single read.
    await expect.poll(() => headerActionGroupNames(page)).toEqual([["清空回收站"]]);
    await expect(page.getByRole("option").first()).toBeVisible();
    await page.getByRole("option").first().click();
    await expect.poll(async () => (await headerActionGroupNames(page)).length).toBe(2);
    const before = await headerActionGroupNames(page);
    const after = await headerActionGroupNames(page);
    expect(after[0]).toEqual(before[0]);
    expect(after[1]).toEqual(["恢复", "永久删除"]);
    expect(await summaryIsLastInTitleRow(page)).toBe(true);
    await expectTitleRowFitsOneLine(page);
  });

  test(`top_r2b transfers download: page actions stay, the header only counts at ${width}px`, async ({ page }) => {
    await page.setViewportSize({ width, height: width === 980 ? 700 : 900 });
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto(`/?scenario=transfer-missing-file&chrome=hidden&delayMs=0`);
    await page.getByRole("button", { name: "使用 Google 登录" }).click();
    await page.getByRole("option", { name: /海边日记.mp4/ }).click({ button: "right" });
    await page.getByRole("menuitem", { name: "下载到 PC" }).click();
    await page.getByRole("button", { name: "确认下载" }).click();
    await expect(page.locator(".mp-toast")).toContainText("已加入下载队列");
    await page.locator(".mp-toast").getByRole("button", { name: "查看", exact: true }).click();
    await expect(page.getByRole("heading", { name: "传输", exact: true })).toBeVisible();
    // Pages render after navigation: poll instead of a single read.
    await expect.poll(() => headerActionGroupNames(page)).toEqual([["全选", "全部暂停", "全部开始"]]);
    await page.getByRole("option", { name: /海边日记.mp4/ }).click();
    // The toggle renames (all visible selected); the set neither shrinks nor reorders.
    // TRF-R6: the header only counts; the one delete is in the tray.
    await expect.poll(() => headerActionGroupNames(page)).toEqual([["取消全选", "全部暂停", "全部开始"]]);
    await expect(page.locator(".mp-selection-bar[data-open='true']").getByRole("button", { name: "删除" })).toHaveCount(1);
    expect(await summaryIsLastInTitleRow(page)).toBe(true);
    await expectTitleRowFitsOneLine(page);
  });

  // worst case: upload queue with the queue segmented control, all 3 tasks selected
  test(`top_r2b transfers upload keeps segmented control and fits at ${width}px`, async ({ page }) => {
    await page.setViewportSize({ width, height: width === 980 ? 700 : 900 });
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto(`/?scenario=m5a-uploads&chrome=hidden&delayMs=0`);
    await page.getByRole("button", { name: "使用 Google 登录" }).click();
    await page.getByRole("button", { name: "上传", exact: true }).click();
    await page.getByRole("menuitem", { name: "上传文件", exact: true }).click();
    await page.getByRole("dialog", { name: "确认上传" }).getByRole("button", { name: "开始上传 3 个文件" }).click();
    await expect(page.locator(".mp-toast")).toContainText("已加入上传队列 3 项");
    await page.locator(".mp-toast").getByRole("button", { name: "查看", exact: true }).click();
    await expect(page.getByRole("heading", { name: "传输", exact: true })).toBeVisible();
    await page.getByRole("button", { name: "已完成", exact: true }).click();
    const task = page.getByRole("option").first();
    await expect(task).toBeVisible();
    // Pages render after navigation: poll instead of a single read.
    await expect.poll(() => headerActionGroupNames(page)).toEqual([["全选", "全部暂停", "全部开始"]]);
    const before = await headerActionGroupNames(page);
    await task.click();
    const single = await headerActionGroupNames(page);
    expect(single[0]).toEqual(before[0]);
    // select all: the widest title row the app can build
    await page.getByRole("button", { name: "全选", exact: true }).click();
    const all = await headerActionGroupNames(page);
    expect(all[0]).toEqual(["取消全选", "全部暂停", "全部开始"]);
    // TRF-R6: the header only counts; the one delete is in the tray.
    expect(all.flat()).not.toContain("移除任务");
    await expect(page.locator(".mp-selection-bar[data-open='true']").getByRole("button", { name: "移除任务" })).toHaveCount(1);
    expect(await page.locator(".mp-selection-header").getByLabel("已选 3 项").count()).toBe(1);
    expect(await summaryIsLastInTitleRow(page)).toBe(true);
    await expectTitleRowFitsOneLine(page);
  });

  test(`top_r2b history: 清除播放历史 set identical before/after selection at ${width}px`, async ({ page }) => {
    await openHistory(page, width);
    // Pages render after navigation: poll instead of a single read.
    await expect.poll(() => headerActionGroupNames(page)).toEqual([["清除播放历史"]]);
    const before = await headerActionGroupNames(page);
    await page.locator(".mp-history-row").first().click();
    await expect.poll(async () => (await headerActionGroupNames(page)).length).toBe(2);
    const after = await headerActionGroupNames(page);
    expect(after[0]).toEqual(before[0]);
    expect(after[1]).toEqual(["删除记录"]);
    expect(await summaryIsLastInTitleRow(page)).toBe(true);
    await expectTitleRowFitsOneLine(page);
  });

  test(`top_r2b shares: refresh stays and actions only append at ${width}px`, async ({ page }) => {
    await openM6(page);
    await page.setViewportSize({ width, height: width === 980 ? 700 : 900 });
    await sharesNav(page).click();
    const table = page.getByRole("table", { name: "分享列表" });
    await expect(table.getByRole("row").nth(1)).toBeVisible();
    await expect(page.getByRole("button", { name: "刷新" })).toBeVisible();
    expect(await headerActionGroupNames(page)).toEqual([]);
    await table.getByRole("row").nth(1).getByRole("checkbox").click();
    expect(await headerActionGroupNames(page)).toEqual([["复制链接", "取消分享"]]);
    await expect(page.getByRole("button", { name: "刷新" })).toBeVisible();
    expect(await summaryIsLastInTitleRow(page)).toBe(true);
    await expectTitleRowFitsOneLine(page);
  });
}
