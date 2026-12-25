import { expect, test } from "@playwright/test";
import path from "node:path";
import { open, signIn } from "./fe01-geometry-helpers";
import { expectSingleOpenBar } from "./helpers/selectionBar";

const testViewportWidth = Number(process.env.MYPIKPAK_E2E_WIDTH ?? 1440);

async function showCollectionTreeIfNeeded(page: import("@playwright/test").Page, width = testViewportWidth) {
  if (width > 1024) return;
  const show = page.getByRole("button", { name: "显示片单树（Ctrl+Shift+B）" });
  await show.waitFor({ state: "visible" });
  await show.click();
}

for (const width of [1440, 980]) {
  test(`COL-4-R2a submenu stays outside the parent menu at ${width}`, async ({ page }) => {
    await open(page, width, 900, "m7b");
    await signIn(page, 16);
    await page.getByRole("button", { name: "全部文件", exact: true }).click();
    const entries = page.getByRole("option");
    await expect(entries.first()).toBeVisible();

    const checkSubmenu = async (flipped: boolean, screenshot: string) => {
      const parent = page.locator('.mp-context-menu[aria-label="条目操作"]');
      const trigger = page.getByRole("menuitem", { name: "加入片单", exact: true });
      await expect(parent).toBeVisible();
      await trigger.hover();
      const submenu = page.getByRole("menu", { name: "最近使用的片单" });
      await expect(submenu).toBeVisible();
      const [parentBox, submenuBox] = await Promise.all([parent.boundingBox(), submenu.boundingBox()]);
      expect(parentBox).not.toBeNull();
      expect(submenuBox).not.toBeNull();
      expect(submenuBox!.x >= parentBox!.x + parentBox!.width || submenuBox!.x + submenuBox!.width <= parentBox!.x).toBe(true);
      expect(submenuBox!.x).toBeGreaterThanOrEqual(8);
      expect(submenuBox!.y).toBeGreaterThanOrEqual(8);
      expect(submenuBox!.x + submenuBox!.width).toBeLessThanOrEqual(width - 8);
      expect(submenuBox!.y + submenuBox!.height).toBeLessThanOrEqual(892);
      expect(submenuBox!.x < parentBox!.x).toBe(flipped);
      await page.screenshot({ path: path.resolve(import.meta.dirname, `../../../.shots/${screenshot}`) });
      await page.keyboard.press("Escape");
    };

    await entries.first().click({ button: "right" });
    await checkSubmenu(false, `col4-submenu-${width}-right.png`);

    const rightMostIndex = await entries.evaluateAll((nodes) => nodes.reduce((best, node, index) => {
      const rect = node.getBoundingClientRect();
      const visible = rect.width > 0 && rect.height > 0 && rect.top >= 0 && rect.bottom <= window.innerHeight && rect.right <= window.innerWidth;
      return visible && rect.right > best.right ? { index, right: rect.right } : best;
    }, { index: 0, right: -Infinity }).index);
    const rightMost = entries.nth(rightMostIndex);
    const rightMostBox = (await rightMost.boundingBox())!;
    await rightMost.click({ button: "right", position: { x: rightMostBox.width - 24, y: rightMostBox.height / 2 } });
    await checkSubmenu(true, `col4-submenu-${width}-flipped.png`);
  });

  test(`COL-4-R1 quick add refreshes the already-open collections page at ${width}`, async ({ page }) => {
    await open(page, width, 900, "m7b");
    await signIn(page, 16);

    await page.getByRole("button", { name: "影库", exact: true }).click();
    await page.getByRole("button", { name: "片单", exact: true }).click();
    await showCollectionTreeIfNeeded(page, width);
    const tree = page.getByRole("region", { name: "片单树" });
    await tree.getByRole("button", { name: "新建片单", exact: true }).click();
    await page.getByRole("textbox", { name: "片单名称" }).fill("即时刷新");
    await page.getByRole("textbox", { name: "片单名称" }).press("Enter");
    await expect(page.getByRole("treeitem", { name: "即时刷新" })).toBeVisible();

    await page.getByRole("button", { name: "全部文件", exact: true }).click();
    const entry = page.getByRole("option").first();
    const entryName = (await entry.innerText()).split("\n")[0]!.trim();
    await entry.click({ button: "right" });
    const addTrigger = page.getByRole("menuitem", { name: "加入片单", exact: true });
    await addTrigger.hover();
    await expect(page.getByRole("menu", { name: "最近使用的片单" })).toBeVisible();
    await page.screenshot({ path: path.resolve(import.meta.dirname, `../../../.shots/col4-context-submenu-${width}.png`) });
    await page.getByRole("menuitem", { name: "选择片单…", exact: true }).click();
    await page.getByRole("checkbox", { name: "即时刷新" }).check();
    await page.getByRole("button", { name: "完成" }).click();

    await page.getByRole("button", { name: "影库", exact: true }).click();
    await page.getByRole("button", { name: "片单", exact: true }).click();
    await showCollectionTreeIfNeeded(page, width);
    await page.getByRole("treeitem", { name: "即时刷新" }).getByRole("button", { name: "即时刷新", exact: true }).click();
    await expect(page.getByRole("option", { name: new RegExp(entryName) })).toBeVisible();
    await showCollectionTreeIfNeeded(page, width);
    await expect(page.locator(".mp-collection-count")).toHaveText("1");
  });
}

test("COL-1 collections assign together, remove and undo without trash", async ({ page }) => {
  await open(page, testViewportWidth, 900, "m7b");
  await signIn(page, 16);
  await page.getByRole("button", { name: "影库", exact: true }).click();
    await page.getByRole("button", { name: "片单", exact: true }).click();
  await showCollectionTreeIfNeeded(page);
  for (const name of ["演员", "系列"]) {
    await page.getByRole("region", { name: "片单树" }).getByRole("button", { name: "新建片单", exact: true }).click();
    await page.getByRole("textbox", { name: "片单名称" }).fill(name);
    await page.getByRole("textbox", { name: "片单名称" }).press("Enter");
    await expect(page.getByRole("region", { name: "片单树" }).getByRole("button", { name, exact: true })).toBeVisible();
  }
  await page.getByRole("button", { name: "全部文件", exact: true }).click();
  const item = page.getByRole("option").first();
  const name = (await item.innerText()).split("\n")[0]!.trim();
  await item.click({ button: "right" });
  await page.getByRole("menuitem", { name: "加入片单" }).click(); await page.getByRole("menuitem", { name: "选择片单…" }).click();
  await page.getByRole("checkbox", { name: "演员" }).check();
  await page.getByRole("checkbox", { name: "系列" }).check();
  await page.getByRole("button", { name: "完成" }).click();
  await page.getByRole("button", { name: "影库", exact: true }).click();
    await page.getByRole("button", { name: "片单", exact: true }).click();
  await showCollectionTreeIfNeeded(page);
  await page.getByRole("region", { name: "片单树" }).getByRole("button", { name: "演员", exact: true }).click();
  await page.getByRole("option", { name: new RegExp(name) }).click();
  await page.getByRole("button", { name: "移出片单" }).click();
  await page.getByRole("button", { name: "撤销" }).click();
  await expect(page.getByRole("option", { name: new RegExp(name) })).toBeVisible();
  await page.getByRole("option", { name: new RegExp(name) }).click();
  await page.getByRole("button", { name: "移出片单" }).click();
  await showCollectionTreeIfNeeded(page);
  await page.getByRole("region", { name: "片单树" }).getByRole("button", { name: "系列", exact: true }).click();
  await page.getByRole("option", { name: new RegExp(name) }).click();
  await page.getByRole("button", { name: "移到回收站" }).click();
  await expect(page.getByRole("dialog").getByRole("button", { name: "移到回收站" })).toBeVisible();
});

test("COL-R10-02 opening a collection folder navigates into it in Files", async ({ page }) => {
  await open(page, testViewportWidth, 900, "m7b");
  await signIn(page, 16);
  await page.getByRole("button", { name: "影库", exact: true }).click();
    await page.getByRole("button", { name: "片单", exact: true }).click();
  await showCollectionTreeIfNeeded(page);
  await page.getByRole("region", { name: "片单树" }).getByRole("button", { name: "新建片单", exact: true }).click();
  await page.getByRole("textbox", { name: "片单名称" }).fill("片库");
  await page.getByRole("textbox", { name: "片单名称" }).press("Enter");
  await page.getByRole("button", { name: "全部文件", exact: true }).click();
  await page.getByRole("option", { name: /旅行照片/ }).first().click({ button: "right" });
  await page.getByRole("menuitem", { name: "加入片单" }).click(); await page.getByRole("menuitem", { name: "选择片单…" }).click();
  await page.getByRole("checkbox", { name: "片库" }).check();
  await page.getByRole("button", { name: "完成" }).click();
  await page.getByRole("button", { name: "影库", exact: true }).click();
    await page.getByRole("button", { name: "片单", exact: true }).click();
  await showCollectionTreeIfNeeded(page);
  await page.getByRole("button", { name: "片库", exact: true }).click();
  const travel = page.getByRole("option", { name: /旅行照片/ });
  await travel.click();
  await travel.dblclick();
  await expect(page.getByRole("heading", { name: "旅行照片", exact: true })).toBeVisible();
});

test("COL-R10-06 collection context menu closes on Escape and restores focus", async ({ page }) => {
  await open(page, testViewportWidth, 900, "m7b");
  await signIn(page, 16);
  await page.getByRole("button", { name: "影库", exact: true }).click();
    await page.getByRole("button", { name: "片单", exact: true }).click();
  await showCollectionTreeIfNeeded(page);
  await page.getByRole("region", { name: "片单树" }).getByRole("button", { name: "新建片单", exact: true }).click();
  await page.getByRole("textbox", { name: "片单名称" }).fill("右键");
  await page.getByRole("textbox", { name: "片单名称" }).press("Enter");
  await page.getByRole("button", { name: "全部文件", exact: true }).click();
  const item = page.getByRole("option").first();
  const name = (await item.innerText()).split("\n")[0]!.trim();
  await item.click({ button: "right" });
  await page.getByRole("menuitem", { name: "加入片单" }).click(); await page.getByRole("menuitem", { name: "选择片单…" }).click();
  await page.getByRole("checkbox", { name: "右键" }).check();
  await page.getByRole("button", { name: "完成" }).click();
  await page.getByRole("button", { name: "影库", exact: true }).click();
    await page.getByRole("button", { name: "片单", exact: true }).click();
  await showCollectionTreeIfNeeded(page);
  await page.getByRole("button", { name: "右键", exact: true }).click();
  const row = page.getByRole("option", { name: new RegExp(name) });
  await row.click();
  await row.click({ button: "right" });
  await expect(page.getByRole("menu", { name: "条目操作" })).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(page.getByRole("menu")).toHaveCount(0);
  await expect(row).toBeFocused();
});

for (const width of [1440, 980]) {
  test(`col_2h collapse and drawer at ${width}`, async ({ page }) => {
    await open(page, width, 900, "m7b"); await signIn(page, 16);
    await page.getByRole("button", { name: "影库", exact: true }).click();
    await page.getByRole("button", { name: "片单", exact: true }).click();
    await showCollectionTreeIfNeeded(page, width);
    await page.getByRole("region", { name: "片单树" }).getByRole("button", { name: "新建片单", exact: true }).click();
    await page.getByRole("textbox", { name: "片单名称" }).fill("抽屉验证"); await page.getByRole("textbox", { name: "片单名称" }).press("Enter");
    if (width === 980) {
      await page.getByRole("button", { name: "收起片单树" }).focus();
      await page.keyboard.press("Escape");
      const show = page.getByRole("button", { name: "显示片单树（Ctrl+Shift+B）" }); await show.click();
      await expect(page.getByRole("tree", { name: "片单树" })).toBeVisible();
      await page.keyboard.press("Escape"); await expect(page.getByRole("tree", { name: "片单树" })).toHaveCount(0);
      await show.click();
    } else {
      await page.mouse.move(0, 0);
      const collapse = page.getByRole("button", { name: "收起片单树" });
      await expect(collapse).toHaveAttribute("title", "收起片单树 (Ctrl+Shift+B)");
      await expect(collapse.locator('[data-icon="sidebar"]')).toHaveCount(1);
      await expect(collapse).toHaveCSS("opacity", "0.55");
      await page.getByRole("button", { name: "收起片单树" }).click();
      await expect(page.getByRole("tree", { name: "片单树" })).toHaveCount(0);
      await page.getByRole("button", { name: "显示片单树（Ctrl+Shift+B）" }).click();
    }
    await expect(page.getByRole("tree", { name: "片单树" })).toBeVisible();
  });

  test(`col_2f_drag_from_files_opens_picker at ${width}`, async ({ page }) => {
    await open(page, width, 900, "m7b"); await signIn(page, 16);
    await page.getByRole("button", { name: "影库", exact: true }).click();
    await page.getByRole("button", { name: "片单", exact: true }).click();
    await showCollectionTreeIfNeeded(page, width);
    await page.getByRole("region", { name: "片单树" }).getByRole("button", { name: "新建片单", exact: true }).click();
    await page.getByRole("textbox", { name: "片单名称" }).fill("快速加入"); await page.getByRole("textbox", { name: "片单名称" }).press("Enter");
    await page.getByRole("button", { name: "全部文件", exact: true }).click();
    const item = page.getByRole("option").first(); const entryName = (await item.innerText()).split("\n")[0]!.trim();
    await item.dragTo(page.getByRole("button", { name: "影库", exact: true }));
    const dialog = page.getByRole("dialog", { name: "加入片单" }); await expect(dialog).toBeVisible();
    await dialog.getByRole("checkbox", { name: "快速加入" }).check(); await dialog.getByRole("button", { name: "完成" }).click();
    const quickAddRow = page.getByRole("option").filter({ hasNotText: entryName }).first();
    const quickAddName = (await quickAddRow.innerText()).split("\n")[0]!.trim();
    await quickAddRow.click({ button: "right" });
    await page.getByRole("menuitem", { name: "加入片单" }).click();
    await page.getByRole("menu", { name: "最近使用的片单" }).getByRole("menuitem", { name: "快速加入" }).click();
    await expect(page.locator(".mp-toast")).toContainText("已加入 快速加入");
    await expect(page.getByRole("option", { name: new RegExp(quickAddName) }).first().locator(".mp-collection-membership")).toHaveAttribute("title", "已在 1 个片单：快速加入");
  });

  test(`col_2f_drag_from_search_opens_picker at ${width}`, async ({ page }) => {
    await open(page, width, 900, "m7a"); await signIn(page, 16);
    const search = page.getByRole("textbox", { name: "搜索云盘文件、文件夹" }); await search.fill("海"); await page.keyboard.press("Enter");
    await expect(page.getByRole("heading", { name: "“海” 的搜索结果" })).toBeVisible();
    const hit = page.getByRole("option", { name: /海边日记/ }).first();
    await hit.dragTo(page.getByRole("button", { name: "影库", exact: true }));
    await expect(page.getByRole("dialog", { name: "加入片单" })).toBeVisible();
  });

  test(`COL-UX floating actions and download menu at ${width}`, async ({ page }) => {
    await open(page, width, 900, "m7b");
    await signIn(page, 16);
    await page.getByRole("button", { name: "影库", exact: true }).click();
    await page.getByRole("button", { name: "片单", exact: true }).click();
    await showCollectionTreeIfNeeded(page, width);
    const empty = page.locator(".mp-collections-content .mp-empty-state");
    await expect(empty.getByRole("heading", { name: "还没有本地片单" })).toBeVisible();
    await expect(page.locator(".mp-collections-sidebar")).not.toContainText("还没有片单");
    await page.getByRole("region", { name: "片单树" }).getByRole("button", { name: "新建片单", exact: true }).click();
    await page.getByRole("textbox", { name: "片单名称" }).fill("下载测试");
    await page.getByRole("textbox", { name: "片单名称" }).press("Enter");
    await page.getByRole("button", { name: "全部文件", exact: true }).click();
    const item = page.getByRole("option").first();
    const name = (await item.innerText()).split("\n")[0]!.trim();
    await item.click({ button: "right" });
    await page.getByRole("menuitem", { name: "加入片单" }).click(); await page.getByRole("menuitem", { name: "选择片单…" }).click();
    await page.getByRole("checkbox", { name: "下载测试" }).check();
    await page.getByRole("button", { name: "完成" }).click();
    await page.getByRole("button", { name: "影库", exact: true }).click();
    await page.getByRole("button", { name: "片单", exact: true }).click();
    await showCollectionTreeIfNeeded(page, width);
    await page.getByRole("button", { name: "下载测试", exact: true }).click();
    const row = page.getByRole("option", { name: new RegExp(name) });
    const stage = page.locator(".mp-collections-content");
    // Measure against the list scroller: Playwright's click can scroll the document by 1 px
    // while the shell's sr-only live region overflows the viewport; the contract is that the
    // list does not move inside its stage.
    const rowOffset = async () => (await row.boundingBox())!.y - (await stage.boundingBox())!.y;
    const before = await rowOffset();
    await row.click();
    expect(await rowOffset()).toBe(before);
    const openBar = await expectSingleOpenBar(page);
    await expect(openBar.getByRole("button").first()).toBeVisible();
    await openBar.evaluate(async (element) => {
      await Promise.all(element.getAnimations().map((animation) => animation.finished.catch(() => undefined)));
    });
    await row.click({ button: "right" });
    await expect(page.getByRole("menuitem", { name: "下载" })).toBeVisible();
    await page.getByRole("menu", { name: "条目操作" }).evaluate(async (element) => {
      await Promise.all(element.getAnimations().map((animation) => animation.finished.catch(() => undefined)));
    });
    await page.getByRole("menuitem", { name: "下载" }).click();
    await expect(page.getByRole("dialog")).toBeVisible();
  });
}

test("col_2i motion assertions", async ({ page }) => {
  await open(page, 1440, 900, "m7b"); await signIn(page, 16);
  await page.getByRole("button", { name: "影库", exact: true }).click();
    await page.getByRole("button", { name: "片单", exact: true }).click();
  const tree = page.getByRole("region", { name: "片单树" });
  await tree.getByRole("button", { name: "新建片单", exact: true }).click();
  await page.getByRole("textbox", { name: "片单名称" }).fill("动效根"); await page.getByRole("textbox", { name: "片单名称" }).press("Enter");
  await tree.getByRole("treeitem", { name: "动效根" }).click({ button: "right" });
  await page.getByRole("menuitem", { name: "新建子片单" }).click();
  await page.getByRole("textbox", { name: "片单名称" }).fill("动效子"); await page.getByRole("textbox", { name: "片单名称" }).press("Enter");
  const root = tree.getByRole("treeitem", { name: "动效根" });
  await root.getByRole("button", { name: "折叠动效根" }).click(); await root.getByRole("button", { name: "展开动效根" }).click();
  const group = root.getByRole("group");
  await expect.poll(() => group.evaluate((element) => getComputedStyle(element).animationName)).toBe("mp-collection-tree-expand");
  const duration = await group.evaluate((element) => element.getAnimations().map((animation) => animation.effect?.getTiming().duration).find((value) => typeof value === "number") ?? 0);
  expect(duration).toBeLessThanOrEqual(200);
  await page.emulateMedia({ reducedMotion: "reduce" });
  await root.getByRole("button", { name: "折叠动效根" }).click(); await root.getByRole("button", { name: "展开动效根" }).click();
  await expect.poll(() => group.evaluate((element) => element.getAnimations().length)).toBe(0);
});

for (const width of [1440, 980]) {
  test(`COL-2.2 hierarchy move, keyboard, descendants and breadcrumb at ${width}`, async ({ page }) => {
    await open(page, width, 900, "m7b"); await signIn(page, 16);
    await page.getByRole("button", { name: "影库", exact: true }).click();
    await page.getByRole("button", { name: "片单", exact: true }).click();
    await showCollectionTreeIfNeeded(page, width);
    const tree = page.getByRole("tree", { name: "片单树" });
    for (const name of ["层级父项", "移动目标"]) {
      await page.getByRole("region", { name: "片单树" }).getByRole("button", { name: "新建片单", exact: true }).click();
      const input = page.getByRole("textbox", { name: "片单名称" }); await input.fill(name); await input.press("Enter");
    }
    await page.getByRole("button", { name: "层级父项", exact: true }).hover();
    await page.getByRole("button", { name: "层级父项 操作" }).click();
    await page.getByRole("menuitem", { name: "新建子片单" }).click();
    const childInput = page.getByRole("textbox", { name: "片单名称" }); await childInput.fill("待移动子项"); await childInput.press("Enter");
    await page.getByRole("button", { name: "待移动子项", exact: true }).hover();
    await page.getByRole("button", { name: "待移动子项 操作" }).click();
    await page.getByRole("menuitem", { name: "移动到…" }).click();
    const dialog = page.getByRole("dialog"); await dialog.getByLabel("目标片单").click(); await page.getByRole("listbox").getByRole("option", { name: "移动目标", exact: true }).click();
    await dialog.getByRole("button", { name: "移动", exact: true }).click();
    const target = tree.getByRole("treeitem", { name: "移动目标" }); await target.focus(); await target.press("ArrowRight");
    await expect(tree.getByRole("treeitem", { name: "待移动子项" })).toBeFocused();
    await tree.getByRole("treeitem", { name: "待移动子项" }).press("Enter");
    await expect(page.getByRole("navigation", { name: "片单路径" })).toContainText("移动目标");
    await expect(page.getByRole("navigation", { name: "片单路径" })).toContainText("待移动子项");
    if (width === 980) {
      const show = page.getByRole("button", { name: "显示片单树（Ctrl+Shift+B）" });
      await show.waitFor({ state: "visible" }); await show.click();
    }
    await tree.getByRole("treeitem", { name: "移动目标" }).getByRole("button", { name: "移动目标", exact: true }).click();
    await expect(page.getByRole("region", { name: "子片单" })).toBeVisible();
    const childCard = page.locator(".mp-child-collection-card");
    const layout = await childCard.evaluate((element) => {
      const [icon, copy, mosaic] = Array.from(element.children) as HTMLElement[];
      return { icon: icon?.getAttribute("data-icon") === "collection", copyClass: copy?.className, copyFlex: copy ? getComputedStyle(copy).flexGrow : "", mosaicClass: mosaic?.className, mosaicMarginLeft: mosaic ? getComputedStyle(mosaic).marginLeft : "" };
    });
    expect(layout).toEqual({ icon: true, copyClass: "mp-collection-card-copy", copyFlex: "1", mosaicClass: "mp-collection-card-mosaic", mosaicMarginLeft: "auto" });
    await page.getByLabel("包含子片单内容").check();
    await expect(page.getByLabel("包含子片单内容")).toBeChecked();
  });
}

for (const width of [1440, 980]) {
  test(`COL-2a delete non-empty collection then undo restores it${width === 980 ? " at 980" : ""}`, async ({ page }) => {
    await open(page, width, 900, "m7b");
    await signIn(page, 16);
    await page.getByRole("button", { name: "影库", exact: true }).click();
    await page.getByRole("button", { name: "片单", exact: true }).click();
    await showCollectionTreeIfNeeded(page, width);
    for (const name of ["撤销片单", "顺序片单"]) {
      await page.getByRole("region", { name: "片单树" }).getByRole("button", { name: "新建片单", exact: true }).click();
      const rootInput = page.getByRole("textbox", { name: "片单名称" });
      await rootInput.fill(name); await rootInput.press("Enter");
    }
    await page.getByRole("button", { name: "撤销片单", exact: true }).hover();
    await page.getByRole("button", { name: "撤销片单 操作" }).click();
    await page.getByRole("menuitem", { name: "新建子片单" }).click();
    const childInput = page.getByRole("textbox", { name: "片单名称" });
    await childInput.fill("子片单"); await childInput.press("Enter");
    await page.getByRole("button", { name: "全部文件", exact: true }).click();
    const item = page.getByRole("option").first();
    const itemName = (await item.innerText()).split("\n")[0]!.trim();
    await item.click({ button: "right" });
    await page.getByRole("menuitem", { name: "加入片单" }).click(); await page.getByRole("menuitem", { name: "选择片单…" }).click();
    await page.getByRole("checkbox", { name: "撤销片单" }).check();
    await page.getByRole("button", { name: "完成" }).click();
    await page.getByRole("button", { name: "影库", exact: true }).click();
    await page.getByRole("button", { name: "片单", exact: true }).click();
    await showCollectionTreeIfNeeded(page, width);
    const rootOrder = () => page.locator(".mp-collections-sidebar .mp-collection-tree-row").evaluateAll((rows) =>
      rows.filter((row) => (row as HTMLElement).style.paddingLeft === "6px")
        .map((row) => row.querySelector(".mp-collection-tree-name span")?.textContent ?? ""),
    );
    const orderBeforeDelete = await rootOrder();
    await page.getByRole("button", { name: "撤销片单", exact: true }).hover();
    await page.getByRole("button", { name: "撤销片单 操作" }).click();
    await page.getByRole("menuitem", { name: "删除片单" }).click();
    const dialog = page.getByRole("dialog");
    await expect(dialog.getByRole("heading", { name: "删除片单“撤销片单”？" })).toBeVisible();
    await expect(dialog).toContainText("包含 1 个子片单、1 个项目，云盘文件不受影响");
    await dialog.getByRole("button", { name: "删除片单" }).click();
    if (width === 980) await page.locator(".mp-collection-drawer-scrim").click();
    await page.getByRole("button", { name: "撤销" }).click();
    await showCollectionTreeIfNeeded(page, width);
    expect(await rootOrder()).toEqual(orderBeforeDelete);
    await expect(page.getByRole("button", { name: "撤销片单", exact: true })).toBeVisible();
    await page.getByRole("button", { name: "撤销片单", exact: true }).click();
    await expect(page.getByRole("option", { name: new RegExp(itemName) })).toBeVisible();
  });
}
