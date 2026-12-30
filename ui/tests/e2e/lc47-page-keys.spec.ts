// LC-47 (live-check round 015): the keys of a page work wherever the focus is; Enter only means yes.
import { expect, test, type Page } from "@playwright/test";
import { showCollectionTreeIfNeeded } from "./helpers/library";
import { openNav, shoot, signInAt, WORKSPACE_PAGES } from "./helpers/lc15-pages";

test.use({ launchOptions: { ignoreDefaultArgs: ["--hide-scrollbars"] } });

const selectedRows = (page: Page) => page.locator('.mp-main-col [aria-selected="true"]:visible');
const marked = (page: Page) => page.evaluate(() => (getSelection()?.toString() ?? "").trim().length);
const selectAllButton = (page: Page) => page.locator(".mp-main-col").getByRole("button", { name: /^(全选|取消全选)/ }).filter({ visible: true }).first();
const countText = async (page: Page) => (await page.locator(".mp-main-col .mp-selection-header:visible").first().innerText()).replace(/\s+/g, " ");

for (const width of [1440, 980] as const) {
  for (const entry of WORKSPACE_PAGES.filter((candidate) => candidate.multiSelect)) {
    test(`KBD-1 Ctrl+A works on ${entry.name} without a click into the list at ${width}`, async ({ page }) => {
      test.setTimeout(60_000);
      await entry.open(page, width);
      // The running download of this scenario ends by itself; count the rows after that.
      if (entry.name === "transfers-download") await expect(page.getByText("2 项未完成下载，3 项已完成")).toBeVisible({ timeout: 30_000 });
      // The page was opened by mouse: the focus is on what was clicked, not on the list.
      await page.keyboard.press("Delete");
      await page.keyboard.press("F2");
      await expect(page.locator('[role="dialog"], [role="alertdialog"]')).toHaveCount(0);
      await expect(selectedRows(page)).toHaveCount(0);

      await selectAllButton(page).click();
      await expect(selectedRows(page).first()).toBeVisible();
      const byButton = { rows: await selectedRows(page).count(), text: await countText(page) };
      await selectAllButton(page).click();
      await expect(selectedRows(page)).toHaveCount(0);
      await page.getByRole("heading").first().click();
      await page.keyboard.press("Control+a");
      await expect(selectedRows(page)).toHaveCount(byButton.rows);
      expect(await countText(page)).toBe(byButton.text);
      expect(await marked(page), "no page text is marked").toBe(0);
      // A second Ctrl+A never clears, and the focus is on the list for the arrow keys.
      await page.keyboard.press("Control+a");
      await expect(selectedRows(page)).toHaveCount(byButton.rows);
      expect(await page.evaluate(() => Boolean(document.activeElement?.closest('[role="option"], tr, [data-entry-id]')))).toBe(true);
      if (entry.name === "files-grid" || entry.name === "history") await shoot(page, `kbd1-${entry.name}-${width}.png`);
    });
  }

  test(`KBD-1 Ctrl+A on the pages with another kind of selection at ${width}`, async ({ page }) => {
    test.setTimeout(120_000);
    const open = (name: string) => WORKSPACE_PAGES.find((entry) => entry.name === name)!.open(page, width);
    const panel = page.locator(".mp-main-col");
    const heading = () => panel.getByRole("heading").filter({ visible: true }).first().click();

    await open("library-works");
    await heading();
    await page.keyboard.press("Control+a");
    await expect(panel.getByText("已选 40 部").first()).toBeVisible();
    expect(await marked(page), "影库: no page text is marked").toBe(0);

    await open("collections");
    // The tree lies over the cards in the narrow window.
    if (width === 980) await panel.getByRole("button", { name: "收起片单树" }).click();
    await panel.getByRole("button", { name: /^预览片单/ }).last().dblclick();
    const title = page.locator(".mp-cinema-stage .mp-cinema-title");
    await expect(title.getByRole("heading", { name: "预览片单" })).toBeVisible();
    await title.getByRole("heading", { name: "预览片单" }).click();
    await page.keyboard.press("Control+a");
    await expect(title.locator(".mp-selection-header").getByLabel("已选 2 项")).toBeVisible();

    await open("archive");
    await panel.getByRole("button", { name: "取消全选" }).click();
    await expect(panel.getByRole("button", { name: "全选", exact: true })).toBeVisible();
    await heading();
    await page.keyboard.press("Control+a");
    await expect(panel.getByRole("button", { name: "取消全选" })).toBeVisible();

    await open("duplicates");
    // The folder holds one group and offers no 全选; the whole drive holds more.
    await panel.getByRole("group", { name: "范围", exact: true }).getByRole("button", { name: "全部文件" }).click();
    await expect(panel.getByRole("button", { name: "取消全选" })).toBeVisible();
    const group = panel.getByRole("checkbox").first();
    await expect(group).toBeChecked();
    await group.click();
    await expect(group).not.toBeChecked();
    await page.keyboard.press("Control+a");
    await expect(group).toBeChecked();

    await open("external-share");
    // LC-116 R4: 保存到网盘 works without a selection too, so the rows show what Ctrl+A did.
    await expect(panel.getByRole("option").first()).toBeVisible();
    await expect(panel.locator('[role="option"][aria-selected="true"]')).toHaveCount(0);
    await page.keyboard.press("Control+a");
    await expect(panel.locator('[role="option"][aria-selected="true"]')).toHaveCount(await panel.getByRole("option").count());
    await expect(panel.getByRole("button", { name: "保存到网盘" })).toBeEnabled();
  });

  test(`KBD-1 a text field keeps Ctrl+A and Delete for its text, a hidden page is not touched at ${width}`, async ({ page }) => {
    await signInAt(page, width, "m7b");
    const search = page.getByRole("textbox", { name: "搜索云盘文件、文件夹" });
    await search.click();
    await search.pressSequentially("abc");
    await page.keyboard.press("Control+a");
    expect(await search.evaluate((node: HTMLInputElement) => (node.selectionEnd ?? 0) - (node.selectionStart ?? 0))).toBe(3);
    await page.keyboard.press("Delete");
    await expect(search).toHaveValue("");
    await expect(selectedRows(page)).toHaveCount(0);
    await page.keyboard.press("Escape");
    await page.keyboard.press("Escape");
    await expect(page.locator('[role="dialog"]')).toHaveCount(0);
    await openNav(page, "回收站");
    await expect(page.getByRole("heading", { name: "回收站", exact: true })).toBeVisible();
    await page.keyboard.press("Control+a");
    await openNav(page, "全部文件");
    await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
    await expect(page.locator('[data-entry-id][aria-selected="true"]:visible')).toHaveCount(0);
  });

  test(`KBD-4 F5, Backspace, Alt+Left and Ctrl+Shift+N at ${width}`, async ({ page }) => {
    await signInAt(page, width, "m7a");
    await page.evaluate(() => { (window as unknown as { keptAlive: boolean }).keptAlive = true; });
    const alive = () => page.evaluate(() => (window as unknown as { keptAlive?: boolean }).keptAlive === true);
    for (const key of ["F5", "Control+r"]) {
      await page.keyboard.press(key);
      await expect(page.locator('[data-entry-id]:visible').first()).toBeVisible();
      expect(await alive(), `${key} never reloads the web view`).toBe(true);
    }
    for (const key of ["Backspace", "Alt+ArrowLeft"]) {
      await page.locator(".mp-file-grid [role=option]").filter({ hasText: "旅行照片" }).first().dblclick();
      await expect(page.getByRole("heading", { name: "旅行照片", exact: true })).toBeVisible();
      await page.keyboard.press(key);
      await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
      expect(await alive()).toBe(true);
    }
    await page.keyboard.press("Control+Shift+N");
    const dialog = page.getByRole("dialog");
    await expect(dialog).toBeVisible();
    await expect(dialog.getByRole("textbox")).toBeFocused();
    await shoot(page, `kbd4-new-folder-${width}.png`);
    await page.keyboard.press("Escape");
    await expect(dialog).toHaveCount(0);
  });

  test(`KBD-5 the buttons name their key at ${width}`, async ({ page }) => {
    await signInAt(page, width, "m7b");
    const column = page.locator("body");
    for (const [name, title, keys] of [
      [/^全选/, "Ctrl+A", "Control+A"],
      [/^刷新/, "F5", "F5 Control+R"],
      [/^新建文件夹/, "Ctrl+Shift+N", "Control+Shift+N"],
      [/^设置/, "Ctrl+,", "Control+,"],
    ] as const) {
      const button = column.getByRole("button", { name }).filter({ visible: true }).first();
      await expect(button).toHaveAttribute("title", new RegExp(`（${title.replace("+", "\\+").replace("+N", "\\+N")}）$`));
      await expect(button).toHaveAttribute("aria-keyshortcuts", keys);
    }
    await expect(page.locator('[aria-keyshortcuts="Control+F"]').first()).toBeVisible();
  });

  test(`KBD-2 KBD-3 the download dialog opens on 确认下载, a held Enter confirms nothing at ${width}`, async ({ page }) => {
    await signInAt(page, width, "m7b");
    const file = page.locator(".mp-file-grid [role=option]").filter({ hasText: "海边日记.mp4" }).first();
    await file.click();
    await file.click({ button: "right" });
    await page.getByRole("menuitem", { name: "下载到 PC", exact: true }).focus();
    // The Enter that chose 下载 stays down while the dialog opens.
    await page.keyboard.down("Enter");
    const dialog = page.getByRole("dialog");
    await expect(dialog).toBeVisible();
    const confirm = dialog.getByRole("button", { name: "确认下载" });
    await expect(confirm).toBeFocused();
    await page.keyboard.down("Enter");
    await page.keyboard.down("Enter");
    await expect(dialog).toBeVisible();
    await page.keyboard.up("Enter");
    await expect(dialog).toBeVisible();
    await shoot(page, `kbd2-download-${width}.png`);
    await page.keyboard.press("Enter");
    await expect(dialog).toHaveCount(0);
  });

  test(`KBD-2 KBD-3 永久删除 opens on its confirming button, the held Delete and Esc delete nothing at ${width}`, async ({ page }) => {
    await WORKSPACE_PAGES.find((entry) => entry.name === "trash")!.open(page, width);
    await page.keyboard.press("Control+a");
    const count = await selectedRows(page).count();
    await page.keyboard.press("Delete");
    const dialog = page.getByRole("dialog");
    await expect(dialog).toBeVisible();
    await expect(dialog.getByRole("button", { name: "永久删除" })).toBeFocused();
    await shoot(page, `kbd2-trash-${width}.png`);
    await page.keyboard.press("Escape");
    await expect(dialog).toHaveCount(0);
    await expect(selectedRows(page)).toHaveCount(count);
  });

  test(`B5 a click in the 片单 tree keeps Ctrl+, and the page keys alive at ${width}`, async ({ page }) => {
    await signInAt(page, width, "m7b");
    await openNav(page, "影库");
    await page.locator(".mp-library-sticky .mp-segmented").getByRole("button", { name: "片单", exact: true }).click();
    await showCollectionTreeIfNeeded(page, width);
    const tree = page.getByRole("region", { name: "片单树" });
    await tree.getByRole("button", { name: "新建片单", exact: true }).click();
    const input = tree.locator(".mp-collection-inline-form input");
    await input.fill("片单甲");
    await input.press("Enter");
    const item = tree.getByRole("treeitem", { name: "片单甲", exact: true });
    await item.locator(":scope > .mp-collection-tree-row").click();
    await page.keyboard.press("Control+,");
    await expect(page.getByRole("dialog", { name: "设置" })).toBeVisible();
    await shoot(page, `b5-settings-from-tree-${width}.png`);
  });
}
