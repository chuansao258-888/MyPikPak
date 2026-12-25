// Round 015 UI pass 7: UI-38 to UI-41 and the correction of UI-9, measured and shot at 1440x900 and 980x720.
import { expect, test, type Page } from "@playwright/test";
import { shoot } from "./helpers/lc15-pages";

test.use({ launchOptions: { ignoreDefaultArgs: ["--hide-scrollbars"] } });


async function signIn(page: Page, width: number, scenario: string, extra = "") {
  await page.setViewportSize({ width, height: width === 980 ? 720 : 900 });
  await page.clock.setFixedTime(new Date("2026-11-22T20:00:00+08:00"));
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto(`/?scenario=${scenario}&chrome=hidden&delayMs=0${extra}`, { timeout: 15_000 });
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
}

const nav = (page: Page, name: string) => page.getByRole("navigation").getByRole("button", { name, exact: true }).click();

/** Lower edge of the filter chips to the upper edge of the first card or row. */
async function chipGap(page: Page): Promise<number> {
  const item = page.locator('[data-entry-id]:visible').first();
  await expect(item).toBeVisible();
  return page.evaluate(() => {
    const shown = (selector: string) => [...document.querySelectorAll<HTMLElement>(selector)].find((node) => node.getClientRects().length > 0)!;
    const chip = shown(".mp-filter-chip").getBoundingClientRect();
    const first = shown(".mp-file-grid, .mp-list-panel, [data-entry-id]").getBoundingClientRect();
    return Math.round((first.top - chip.bottom) * 10) / 10;
  });
}

for (const width of [1440, 980] as const) {
  test(`UI-39 the chips keep 12 px to the first row at ${width}`, async ({ page }) => {
    test.setTimeout(90_000);
    await signIn(page, width, "m7a");
    const gaps: Record<string, number> = {};
    gaps.files = await chipGap(page);
    await shoot(page, `ui39-files-${width}.png`);
    await page.getByRole("button", { name: "列表视图" }).click();
    gaps.filesList = await chipGap(page);
    await page.getByRole("button", { name: "网格视图" }).click();
    await nav(page, "最近添加");
    await expect(page.getByRole("heading", { name: "最近添加", exact: true })).toBeVisible();
    gaps.recent = await chipGap(page);
    await shoot(page, `ui39-recent-${width}.png`);
    await nav(page, "已加星标");
    await expect(page.getByRole("heading", { name: "已加星标", exact: true })).toBeVisible();
    gaps.starred = await chipGap(page);
    await shoot(page, `ui39-starred-${width}.png`);
    const field = page.getByRole("textbox", { name: "搜索云盘文件、文件夹" });
    await field.fill("海");
    await field.press("Enter");
    await expect(page.locator(".mp-search-results")).toBeVisible();
    gaps.search = await chipGap(page);
    await shoot(page, `ui39-search-${width}.png`);
    for (const [name, gap] of Object.entries(gaps)) expect.soft(Math.abs(gap - 12), `${name} ${JSON.stringify(gaps)}`).toBeLessThanOrEqual(1);
  });

  // Up to 1120 px the field is an icon, so the second width is the narrowest one with a label.
  const labelWidth = width === 980 ? 1130 : width;
  test(`UI-40 the sort field shows its whole label while there is room at ${labelWidth}`, async ({ page }) => {
    await signIn(page, labelWidth, "m7a");
    const trigger = page.locator(".mp-sort-trigger:visible");
    await expect(trigger).toBeVisible();
    for (const label of ["修改时间（最新优先）", "修改时间（最早优先）", "大小（从大到小）", "名称（升序）"]) {
      if ((await trigger.textContent())?.trim() !== label) {
        await trigger.click();
        const option = page.getByRole("menuitemradio", { name: label });
        if (!await option.count()) { await page.keyboard.press("Escape"); continue; }
        await option.click();
      }
      await expect(trigger).toContainText(label);
      const cut = await trigger.locator(".mp-menu-trigger-value").evaluate((node) => node.scrollWidth - node.clientWidth);
      expect.soft(cut, `${label} is not cut`).toBeLessThanOrEqual(0);
      if (label.startsWith("修改时间（最新")) await shoot(page, `ui40-sort-${labelWidth}.png`);
    }
    // The page title and the tools stay on one row, inside the panel.
    const row = await page.locator(".mp-content-title-row--pinned").evaluate((node) => node.scrollWidth - node.clientWidth);
    expect(row).toBeLessThanOrEqual(0);
  });

  test(`UI-41 the share dialog fits its content at ${width}`, async ({ page }) => {
    await signIn(page, width, "m7a");
    const folder = page.locator(".mp-file-grid [role=option]").filter({ hasText: "旅行照片" }).first();
    await folder.click({ button: "right" });
    await page.getByRole("menuitem", { name: "分享", exact: true }).click();
    const dialog = page.getByRole("dialog", { name: "分享详情" });
    await expect(dialog).toBeVisible();
    const read = () => dialog.evaluate((panel) => {
      const body = panel.querySelector<HTMLElement>(".mp-dialog-body")!;
      const name = panel.querySelector<HTMLElement>(".mp-share-summary > div:last-child")!.getBoundingClientRect();
      const field = panel.querySelector<HTMLElement>(".mp-share-field")!.getBoundingClientRect();
      return { gap: field.top - name.bottom, hidden: body.scrollHeight - body.clientHeight };
    });
    const folderLook = await read();
    await shoot(page, `ui41-share-folder-${width}.png`);
    expect.soft(folderLook.gap, "no hole between the name and 有效期").toBeLessThanOrEqual(24);
    expect.soft(folderLook.hidden, "nothing of the body is cut").toBeLessThanOrEqual(0);
    await page.keyboard.press("Escape");
    await expect(dialog).toHaveCount(0);
    await page.locator(".mp-file-grid [role=option]").filter({ hasText: "海边日记.mp4" }).first().click({ button: "right" });
    await page.getByRole("menuitem", { name: "分享", exact: true }).click();
    await expect(dialog).toBeVisible();
    const fileLook = await read();
    await shoot(page, `ui41-share-file-${width}.png`);
    expect.soft(fileLook.gap, "file: gap name to 有效期").toBeLessThanOrEqual(24);
    expect.soft(fileLook.hidden, "file: nothing of the body is cut").toBeLessThanOrEqual(0);
  });

  test(`UI-38 one indent per level in the tree of 片单, UI-9 no cross in 移动到… at ${width}`, async ({ page }) => {
    test.setTimeout(90_000);
    await signIn(page, width, "m7b");
    await nav(page, "影库");
    await page.locator(".mp-library-sticky .mp-segmented").getByRole("button", { name: "片单", exact: true }).click();
    if (width <= 1024) await page.getByRole("button", { name: "显示片单树（Ctrl+Shift+B）" }).click();
    const tree = page.getByRole("region", { name: "片单树" });
    const create = async (parent: string | null, name: string) => {
      if (parent) {
        await tree.getByRole("treeitem", { name: parent, exact: true }).locator(":scope > .mp-collection-tree-row").click({ button: "right" });
        await page.getByRole("menuitem", { name: "新建子片单" }).click();
      } else await tree.getByRole("button", { name: "新建片单", exact: true }).click();
      const input = tree.locator(".mp-collection-inline-form input");
      await input.fill(name);
      await input.press("Enter");
      await expect(tree.getByRole("treeitem", { name, exact: true })).toBeVisible();
    };
    await create(null, "片单甲");
    await create(null, "片单乙");
    await create("片单甲", "片单甲子");
    await create("片单甲子", "片单甲孙");
    await create("片单乙", "片单乙子");
    const iconX = async (name: string) => (await tree.getByRole("treeitem", { name, exact: true })
      .locator(':scope > .mp-collection-tree-row [data-icon="collection"]').boundingBox())!.x;
    const x = {
      a: await iconX("片单甲"), b: await iconX("片单乙"),
      aChild: await iconX("片单甲子"), bChild: await iconX("片单乙子"), aGrand: await iconX("片单甲孙"),
    };
    await page.mouse.move(width - 40, 400);
    await shoot(page, `ui38-tree-${width}.png`);
    expect.soft(x.a, JSON.stringify(x)).toBe(x.b);
    expect.soft(x.aChild, JSON.stringify(x)).toBe(x.bChild);
    expect.soft(x.aChild, JSON.stringify(x)).toBeGreaterThan(x.a);
    expect.soft(x.aGrand, JSON.stringify(x)).toBeGreaterThan(x.aChild);

    await tree.getByRole("treeitem", { name: "片单乙子", exact: true }).click({ button: "right" });
    await page.getByRole("menuitem", { name: "移动到…" }).click();
    const move = page.getByRole("dialog", { name: "移动到…" });
    await expect(move).toBeVisible();
    await shoot(page, `ui9-move-${width}.png`);
    await expect.soft(move.getByRole("button", { name: "关闭" })).toHaveCount(0);
    await expect.soft(move.getByRole("button", { name: "取消" })).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(move).toHaveCount(0);
  });
}
