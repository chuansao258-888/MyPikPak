import { expect, test, type Page } from "@playwright/test";

async function signIn(page: Page, scenario: string, width: number, height = 900) {
  await page.setViewportSize({ width, height });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto(`/?scenario=${scenario}&chrome=hidden&delayMs=0`);
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
}

async function refreshStyle(page: Page) {
  const button = page.getByRole("button", { name: "刷新", exact: true });
  await expect(page.locator("[data-page-shell]")).toHaveCount(0);
  await expect(button).toBeVisible();
  return button.evaluate((node) => {
    const style = getComputedStyle(node);
    return {
      width: style.width,
      height: style.height,
      color: style.color,
      backgroundColor: style.backgroundColor,
      borderRadius: style.borderRadius,
      borderTopWidth: style.borderTopWidth,
      borderTopColor: style.borderTopColor,
      display: style.display,
      title: node.getAttribute("title"),
    };
  });
}

async function shareRefreshStyle(page: Page, width: number) {
  await signIn(page, "share-lifecycle", width);
  await page.getByRole("navigation").getByRole("button", { name: "我的分享", exact: true }).click();
  await expect(page.locator(".mp-share-table")).toBeVisible();
  const button = page.getByRole("button", { name: "刷新", exact: true });
  await expect(button).toBeEnabled();
  return refreshStyle(page);
}

async function trashRefreshStyle(page: Page, width: number) {
  await signIn(page, "m4-writes", width);
  await page.getByRole("navigation").getByRole("button", { name: "回收站", exact: true }).click();
  await expect(page.getByRole("heading", { name: "回收站", exact: true })).toBeVisible();
  const button = page.getByRole("button", { name: "刷新", exact: true });
  await expect(button).toBeEnabled();
  return refreshStyle(page);
}

async function cloudRefreshStyle(page: Page, width: number) {
  await signIn(page, "m5b", width);
  await page.getByRole("button", { name: /云下载，\d+ 个活动任务/ }).hover();
  const summary = page.getByRole("region", { name: "传输摘要" });
  await expect(summary).toBeVisible();
  await summary.getByRole("button", { name: "完整传输", exact: true }).click();
  await expect(page.getByRole("heading", { name: "云任务", exact: true })).toBeVisible();
  const button = page.getByRole("button", { name: "刷新", exact: true });
  await expect(button).toBeEnabled();
  return refreshStyle(page);
}

test("uxc_f_network_pages_share_refresh_button", async ({ page }) => {
  for (const width of [1440, 980]) {
    const shares = await shareRefreshStyle(page, width);
    const trash = await trashRefreshStyle(page, width);
    const cloud = await cloudRefreshStyle(page, width);
    for (const style of [trash, cloud]) {
      expect(style).toEqual(shares);
    }
    expect(shares.title).toBe("刷新（F5）");
  }
});

function readSharesTable(page: Page) {
  return page.evaluate(() => {
    const table = document.querySelector<HTMLElement>(".mp-share-table")!;
    const wrap = document.querySelector<HTMLElement>(".mp-share-table-wrap")!;
    const headers = [...table.querySelectorAll<HTMLElement>("thead th")];
    const cells = [...table.querySelectorAll<HTMLElement>("tbody tr:first-child td")];
    const visible = (node: HTMLElement) => getComputedStyle(node).display !== "none";
    const headerRects = headers.filter(visible).map((node) => Math.round(node.getBoundingClientRect().width));
    const cellRects = cells.filter(visible).map((node) => Math.round(node.getBoundingClientRect().width));
    const last = headers.filter(visible).at(-1)!;
    return {
      wrapRight: Math.round(wrap.getBoundingClientRect().right),
      tableRight: Math.round(table.getBoundingClientRect().right),
      lastRight: Math.round(last.getBoundingClientRect().right),
      actionWidth: Math.round(last.getBoundingClientRect().width),
      nameWidth: Math.round(headers[0]!.getBoundingClientRect().width),
      headerRects,
      cellRects,
      overflow: wrap.scrollWidth - wrap.clientWidth,
    };
  });
}

async function openSharesTable(page: Page, width: number) {
  await signIn(page, "share-lifecycle", width);
  await page.getByRole("navigation").getByRole("button", { name: "我的分享", exact: true }).click();
  await expect(page.getByRole("table", { name: "分享列表" })).toBeVisible();
  return readSharesTable(page);
}

test("uxc_h_shares_980_no_trailing_gap", async ({ page }) => {
  const wide = await openSharesTable(page, 1440);
  expect(Math.abs(wide.lastRight - wide.tableRight)).toBeLessThanOrEqual(16);
  // FB-17: the 操作 column uses the shared 56px template.
  expect(wide.actionWidth).toBeGreaterThanOrEqual(52);
  expect(wide.actionWidth).toBeLessThanOrEqual(60);

  const compact = await openSharesTable(page, 980);
  // FB-17: 关注人数 (88px) collapses at compact width; 修改时间 keeps its 132px
  // template and the action track stays 56px so the cell never clips its button.
  expect(compact.actionWidth).toBeLessThanOrEqual(60);
  // FB-17: compact hides 关注人数 (88px) while 修改时间 stays; the name keeps a
  // usable flexible track at 980 rather than collapsing.
  expect(compact.nameWidth).toBeGreaterThan(wide.nameWidth - 160);
  expect(Math.abs(compact.lastRight - compact.tableRight)).toBeLessThanOrEqual(16);
  expect(Math.abs(compact.lastRight - compact.wrapRight)).toBeLessThanOrEqual(16);
  expect(compact.overflow).toBeLessThanOrEqual(1);
  // The header and body rows keep one shared track template.
  expect(compact.headerRects).toEqual(compact.cellRects);
});
