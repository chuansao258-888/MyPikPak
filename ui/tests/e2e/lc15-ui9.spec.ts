// Round 015, review UI-A: every changed state in the real preview, with screenshots at 1440x900 and 980x720.
import fs from "node:fs";
import path from "node:path";
import { expect, test, type Page } from "@playwright/test";
import { openLibraryImport, showCollectionTreeIfNeeded } from "./helpers/library";

const SHOTS_DIR = path.resolve(import.meta.dirname, "../../../.local/runs/lc15/shots-r9");
test.use({ launchOptions: { ignoreDefaultArgs: ["--hide-scrollbars"] } });
test.beforeAll(() => { fs.mkdirSync(SHOTS_DIR, { recursive: true }); });

const nav = (page: Page, name: string) => page.getByRole("navigation").getByRole("button", { name, exact: true });
const fileName = async (row: ReturnType<Page["locator"]>) => (await row.innerText()).split("\n")[0]!.trim();

for (const width of [1440, 980] as const) {
  const shot = (page: Page, name: string) => page.screenshot({ path: path.join(SHOTS_DIR, `${name}-${width}.png`) });
  async function open(page: Page, scenario: string, extra = "", motion: "reduce" | "no-preference" = "reduce") {
    await page.setViewportSize({ width, height: width === 980 ? 720 : 900 });
    await page.clock.setFixedTime(new Date("2026-11-22T20:00:00+08:00"));
    await page.emulateMedia({ reducedMotion: motion });
    await page.goto(`/?scenario=${scenario}&chrome=hidden&delayMs=0${extra}`, { timeout: 15_000 });
    await page.getByRole("button", { name: "使用 Google 登录" }).click();
    await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
  }

  test(`A1 a second 批量重命名 shows the running one at ${width}`, async ({ page }) => {
    test.setTimeout(90_000);
    await open(page, "brn", "&writeDelayMs=2500");
    const options = page.getByRole("option");
    const names = [await fileName(options.nth(0)), await fileName(options.nth(1))];
    await options.nth(0).click();
    await options.nth(1).click({ modifiers: ["Control"] });
    await page.getByRole("button", { name: "批量重命名…" }).click();
    const dialog = page.getByRole("dialog", { name: "批量重命名" });
    await dialog.getByRole("button", { name: "编号" }).click();
    await dialog.getByRole("button", { name: "重命名 2 项" }).click();
    await expect(dialog.getByRole("progressbar")).toBeVisible();
    await expect(dialog.getByText("正在重命名，完成后再试")).toHaveCount(0);
    await page.keyboard.press("Escape");
    await expect(dialog).toHaveCount(0);
    // Two other files, by right click: the progress of the first batch covers the selection bar.
    await options.nth(2).click();
    await options.nth(3).click({ modifiers: ["Control"] });
    await options.nth(3).click({ button: "right" });
    await page.getByRole("menuitem", { name: "批量重命名…" }).click();
    await expect(dialog.getByText("正在重命名，完成后再试")).toBeVisible();
    await expect(dialog.getByRole("progressbar")).toBeVisible();
    await shot(page, "a1-rename-while-running");
    await expect(page.getByText("已重命名 2 项", { exact: true })).toBeVisible({ timeout: 15_000 });
    for (const [index, name] of names.entries()) {
      const dot = name.lastIndexOf(".");
      const renamed = dot > 0 ? `${name.slice(0, dot)} ${index + 1}${name.slice(dot)}` : `${name} ${index + 1}`;
      await expect(page.getByText(renamed, { exact: true }).first()).toBeVisible();
    }
  });

  test(`A2 B3 the 片单 submenu takes a slow click and the keyboard at ${width}`, async ({ page }) => {
    test.setTimeout(90_000);
    await open(page, "m7b", "", "no-preference");
    await nav(page, "影库").click();
    await page.getByRole("button", { name: "片单", exact: true }).click();
    await showCollectionTreeIfNeeded(page, width);
    await page.getByRole("region", { name: "片单树" }).getByRole("button", { name: "新建片单", exact: true }).click();
    await page.getByRole("textbox", { name: "片单名称" }).fill("慢点击");
    await page.getByRole("textbox", { name: "片单名称" }).press("Enter");
    await expect(page.getByRole("treeitem", { name: "慢点击" })).toBeVisible();
    await nav(page, "全部文件").click();
    const options = page.getByRole("option");
    const menu = page.locator('.mp-context-menu[aria-label="条目操作"]');
    const trigger = page.getByRole("menuitem", { name: "加入片单", exact: true });
    const submenu = page.getByRole("menu", { name: "最近使用的片单" });

    // 选择片单… with a slow press opens the picker; it also makes 慢点击 a recent 片单.
    await options.nth(0).click({ button: "right" });
    await trigger.hover();
    await submenu.getByRole("menuitem", { name: "选择片单…" }).click({ delay: 250 });
    await page.getByRole("checkbox", { name: "慢点击" }).check();
    await page.getByRole("button", { name: "完成" }).click();

    // A recent 片单 with a slow press adds the entry.
    const second = await fileName(options.nth(1));
    await options.nth(1).click({ button: "right" });
    await trigger.hover();
    await submenu.getByRole("menuitem", { name: "慢点击" }).click({ delay: 250 });
    await expect(page.locator(".mp-toast")).toContainText("已加入 慢点击");
    await expect(menu).toHaveCount(0);
    await expect(options.filter({ hasText: second }).first().locator(".mp-collection-membership")).toHaveAttribute("title", "已在 1 个片单：慢点击");

    // The keyboard: → goes in, ← goes back, Enter goes in, Esc goes back, a second Esc closes.
    await options.nth(2).click({ button: "right" });
    await expect(menu).toBeVisible();
    for (let step = 0; step < 20 && !(await trigger.evaluate((node) => node === document.activeElement)); step += 1) {
      await page.keyboard.press("ArrowDown");
    }
    await page.keyboard.press("ArrowRight");
    await expect(submenu.getByRole("menuitem", { name: "慢点击" })).toBeFocused();
    await page.keyboard.press("ArrowDown");
    await expect(submenu.getByRole("menuitem", { name: "选择片单…" })).toBeFocused();
    await shot(page, "b3-submenu-keyboard");
    await page.keyboard.press("ArrowLeft");
    await expect(submenu).toHaveCount(0);
    await expect(trigger).toBeFocused();
    await page.keyboard.press("Enter");
    await expect(submenu.getByRole("menuitem", { name: "慢点击" })).toBeFocused();
    await page.keyboard.press("Escape");
    await expect(submenu).toHaveCount(0);
    await expect(menu).toBeVisible();
    await expect(trigger).toBeFocused();
    await page.keyboard.press("Escape");
    await expect(menu).toHaveCount(0);
  });

  test(`A2 the search results take a slow click on the submenu at ${width}`, async ({ page }) => {
    await open(page, "m7a", "", "no-preference");
    await page.getByRole("textbox", { name: "搜索云盘文件、文件夹" }).fill("海");
    await page.keyboard.press("Enter");
    await page.getByRole("option", { name: /海边日记/ }).first().click({ button: "right" });
    await page.getByRole("menuitem", { name: "加入片单", exact: true }).hover();
    await page.getByRole("menu", { name: "最近使用的片单" }).getByRole("menuitem", { name: "选择片单…" }).click({ delay: 250 });
    await expect(page.getByRole("dialog", { name: "加入片单" })).toBeVisible();
  });

  test(`A3 U2 history deletes run side by side at ${width}`, async ({ page }) => {
    await open(page, "history-list", "&historyDeleteFailMs=1500");
    await nav(page, "播放历史").click();
    const rows = page.locator(".mp-history-row");
    await expect(rows).toHaveCount(5);
    const order = () => rows.evaluateAll((nodes) => nodes.map((node) => node.getAttribute("data-entry-id")));
    const before = await order();
    const remove = async (name: string) => {
      await rows.filter({ hasText: name }).hover();
      await page.getByRole("button", { name: `删除记录 ${name}` }).click();
    };
    const dialog = page.getByRole("dialog", { name: "删除 1 条播放记录？" });
    await remove("已删除样片.mp4");
    await dialog.getByRole("button", { name: "删除记录" }).click();
    await expect(rows).toHaveCount(4);
    // A second dialog, opened and cancelled while the first request is under way.
    await remove("旅行合集.mp4");
    await dialog.getByRole("button", { name: "取消" }).click();
    await expect(page.getByText("删除播放记录失败，请重试。")).toBeVisible();
    await expect(rows).toHaveCount(5);
    expect(await order()).toEqual(before);
    await shot(page, "a3-history-delete-failed");
    // Later deletes still work.
    await remove("旅行合集.mp4");
    await dialog.getByRole("button", { name: "删除记录" }).click();
    await expect(rows).toHaveCount(4);
    await expect(page.getByText("已删除 1 条记录")).toBeVisible();
    await expect(page.getByText("删除播放记录失败，请重试。")).toHaveCount(0);
    await page.getByRole("button", { name: "清除播放历史" }).click();
    await page.getByRole("button", { name: "确认清除" }).click();
    await expect(page.getByText("暂无播放历史")).toBeVisible();
    await shot(page, "u2-history-cleared");
  });

  test(`B2 a scrolled list is reached with Tab at ${width}`, async ({ page }) => {
    await open(page, "large-folder");
    const list = page.getByRole("listbox", { name: "文件与文件夹列表" });
    await expect(list.getByRole("option").first()).toBeVisible();
    await page.locator(".mp-content-scroll").first().evaluate((node) => { node.scrollTop = node.scrollHeight / 2; });
    await expect(list.locator('[data-entry-id="large-item-0"]')).toHaveCount(0);
    await expect(list.locator('[role="option"][tabindex="0"]')).toHaveCount(1);
    // From the last control before the list, without scrolling back up to it.
    await page.getByRole("group", { name: "筛选类别" }).getByRole("button").last().evaluate((node: HTMLElement) => node.focus({ preventScroll: true }));
    await page.keyboard.press("Tab");
    await expect(list.locator('[role="option"]:focus')).toHaveCount(1);
    const index = await page.evaluate(() => Number(document.activeElement?.getAttribute("aria-posinset")));
    expect(index).toBeGreaterThan(100);
    await shot(page, "b2-scrolled-tab-stop");
  });

  test(`B6 the settings keep the focus while a value is saved at ${width}`, async ({ page }) => {
    await open(page, "m7b", "&settingsSaveDelayMs=2500");
    await page.getByRole("button", { name: "设置" }).click();
    const dialog = page.getByRole("dialog", { name: "设置" });
    await dialog.getByRole("button", { name: "外观" }).click();
    const tile = dialog.locator(".mp-wallpaper-tile").nth(1);
    await tile.focus();
    await page.keyboard.press("Enter");
    await expect(tile).toHaveAttribute("aria-pressed", "true");
    await expect(tile).toBeEnabled();
    await expect(tile).toBeFocused();
    for (const other of await dialog.locator(".mp-wallpaper-tile").all()) await expect(other).toHaveCSS("opacity", "1");
    await shot(page, "b6-wallpaper-while-saving");
    await dialog.getByRole("button", { name: "下载到 PC" }).click();
    const input = dialog.getByRole("textbox", { name: "全局下载限速" });
    await input.fill("2048");
    await input.press("Enter");
    await expect(input).toBeFocused();
    await expect(input).toBeEnabled();
    await expect(dialog.getByRole("button", { name: "应用" })).toBeEnabled();
    await shot(page, "b6-download-limit");
  });

  test(`C1 the failures stay counted while a running task is removed at ${width}`, async ({ page }) => {
    await open(page, "m5b", "&cloudRemoveDelayMs=4000");
    const ball = page.getByRole("button", { name: /^云下载，\d+ 个活动任务$/ });
    await expect(ball).toHaveAccessibleName("云下载，2 个活动任务");
    await ball.hover();
    const panel = page.getByRole("region", { name: "传输摘要" });
    const row = panel.locator(".mp-bubble-recent-row").filter({ hasText: "海边纪录片.mkv" });
    await row.hover();
    await panel.getByRole("button", { name: "移除任务 海边纪录片.mkv" }).click();
    await page.getByRole("dialog", { name: "删除任务？" }).getByRole("button", { name: "确定", exact: true }).click();
    await expect(row).toHaveCount(0);
    await expect(ball).toHaveAccessibleName("云下载，1 个活动任务");
    await panel.getByRole("tab", { name: "完成", exact: true }).click();
    await expect(panel.getByRole("button", { name: /1 项任务失败/ })).toBeVisible();
    await shot(page, "c1-bubble-while-removing");
  });

  test(`C2 a cloud torrent reaches the viewer card at ${width}`, async ({ page }) => {
    await open(page, "m7a", "&mediaPlayback=1");
    const list = page.getByRole("listbox", { name: "文件与文件夹列表" });
    const doc = list.getByRole("option", { name: /拍摄清单\.pdf/ });
    const entryId = await doc.getAttribute("data-entry-id");
    await doc.click();
    await page.keyboard.press("F2");
    const rename = page.getByRole("dialog");
    await rename.getByRole("textbox").fill("种子.torrent");
    await rename.getByRole("textbox").press("Enter");
    const torrent = list.getByRole("option", { name: /种子\.torrent/ });
    await expect(torrent).toBeVisible();
    await expect(rename).toHaveCount(0);
    await torrent.dblclick();
    await expect.poll(() => page.evaluate(() => window.previewPlaybackOpens)).toEqual([{ entryId, expectedSessionId: "fixture-session-1" }]);
    // The viewer is a window of its own; its preview shows the card with the file of the fixture.
    await page.goto("/?scenario=viewer-preview-unsupported&chrome=hidden&delayMs=0", { timeout: 15_000 });
    await expect(page.getByText("此格式暂不支持预览")).toBeVisible();
    await shot(page, "c2-viewer-card");
  });

  test(`C3 a refresh with an unreadable answer offers 重试 at ${width}`, async ({ page }) => {
    await open(page, "m7a");
    const list = page.getByRole("listbox", { name: "文件与文件夹列表" });
    await expect(list.getByRole("option").first()).toHaveAttribute("aria-setsize", "16");
    await page.evaluate(() => { window.previewBreakNextRead = true; });
    await page.getByRole("button", { name: "刷新", exact: true }).click();
    const notice = page.locator(".mp-inline-notice--error");
    await expect(notice).toBeVisible();
    const retry = notice.getByRole("button", { name: "重试" });
    await retry.scrollIntoViewIfNeeded();
    const last = list.getByRole("option").last();
    await expect(last).toHaveAttribute("aria-posinset", "16");
    await expect(last).toHaveAttribute("aria-setsize", "16");
    await expect(last).toBeInViewport();
    await shot(page, "c3-refresh-retry");
    await retry.click();
    await expect(notice).toHaveCount(0);
  });

  test(`C4 the library import says why nothing can be chosen at ${width}`, async ({ page }) => {
    await open(page, "library", "&libraryMembersFailMs=300");
    await nav(page, "影库").click();
    await openLibraryImport(page, width);
    const dialog = page.getByRole("dialog", { name: "导入到影库" });
    const row = dialog.getByRole("button", { name: "选择 影库示例 A" });
    const message = dialog.getByText("暂时无法确认哪些文件夹已在影库中，先不能选择。");
    await expect(message).toBeVisible();
    await expect(row).toBeDisabled();
    await expect(row).toHaveCSS("color", "rgba(0, 0, 0, 0)"); // no tick: nothing says it is in the library
    const field = (await dialog.locator(".mp-import-search").boundingBox())!;
    const notice = (await dialog.locator(".mp-import-members-failed").boundingBox())!;
    expect(notice.x).toBeCloseTo(field.x, 0);
    expect(notice.x + notice.width).toBeLessThanOrEqual(field.x + field.width + 1);
    await shot(page, "c4-membership-failed");
    await dialog.getByRole("button", { name: "重试" }).click();
    await expect(message).toHaveCount(0);
    await expect(row).toBeEnabled();
    await row.click();
    await expect(dialog.getByRole("button", { name: "导入", exact: true })).toBeEnabled();
    await shot(page, "c4-membership-after-retry");
  });

  test(`U1 the search panel stays open while its rows are removed at ${width}`, async ({ page }) => {
    await open(page, "m7a");
    const field = page.getByRole("textbox", { name: "搜索云盘文件、文件夹" });
    for (const word of ["海边", "夜空"]) {
      await field.fill(word);
      await page.keyboard.press("Enter");
      await expect(page.getByRole("heading", { name: `“${word}” 的搜索结果` })).toBeVisible();
    }
    await field.click();
    const panel = page.locator(".mp-search-overlay");
    await expect(panel).toBeVisible();
    const rows = panel.locator(".mp-search-history-row");
    await expect(rows).toHaveCount(2);
    const remove = panel.getByRole("button", { name: "移除 夜空" });
    await remove.focus();
    await page.keyboard.press("Enter");
    await expect(rows).toHaveCount(1);
    await expect(panel).toBeVisible();
    await shot(page, "u1-history-row-removed");
    await page.keyboard.press("Escape");
    await expect(panel).toHaveCount(0);
  });
}
