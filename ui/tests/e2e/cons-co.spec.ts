import { expect, test, type Page } from "@playwright/test";
import { open, signIn } from "./fe01-geometry-helpers";

// CONS fix (co lane): collections + archive. Rules: CONS-R2/R3/R4/R5/R8/R9 (SEL-A03, CON-A-2, CON-R-4, CON-S-5).

async function showCollectionTreeIfNeeded(page: Page, width: number) {
  if (width > 1024) return;
  const show = page.getByRole("button", { name: "显示片单树（Ctrl+Shift+B）" });
  // The drawer is only closed on first entry; later visits may already show the tree.
  await show.waitFor({ state: "visible", timeout: 3_000 }).then(() => show.click()).catch(() => undefined);
}

async function createCollection(page: Page, name: string, width: number) {
  await page.getByRole("button", { name: "影库", exact: true }).click();
  await page.getByRole("button", { name: "片单", exact: true }).click();
  await showCollectionTreeIfNeeded(page, width);
  await page.getByRole("region", { name: "片单树" }).getByRole("button", { name: "新建片单", exact: true }).click();
  await page.getByRole("textbox", { name: "片单名称" }).fill(name);
  await page.getByRole("textbox", { name: "片单名称" }).press("Enter");
  await expect(page.getByRole("treeitem", { name })).toBeVisible();
}

async function addToCollection(page: Page, entryName: string, collection: string) {
  await page.getByRole("button", { name: "全部文件", exact: true }).click();
  await expect(page.getByRole("option").first()).toBeVisible();
  await page.getByRole("option", { name: new RegExp(entryName) }).first().click({ button: "right" });
  await page.getByRole("menuitem", { name: "加入片单", exact: true }).click();
  await page.getByRole("menuitem", { name: "选择片单…" }).click();
  await page.getByRole("checkbox", { name: collection }).check();
  await page.getByRole("button", { name: "完成" }).click();
}

async function openCollectionList(page: Page, collection: string, width: number) {
  const tree = page.getByRole("region", { name: "片单树" });
  if (!(await tree.isVisible().catch(() => false))) {
    await page.getByRole("button", { name: "影库", exact: true }).click();
    await page.getByRole("button", { name: "片单", exact: true }).click();
    await showCollectionTreeIfNeeded(page, width);
  }
  await tree.getByRole("button", { name: collection, exact: true }).click();
  const viewBtn = page.getByRole("button", { name: "列表视图" });
  if (await viewBtn.count()) await viewBtn.first().click();
  // The sort <select> also exposes role=option; scope all row checks to the listbox.
  return page.getByRole("listbox", { name: "文件与文件夹列表" });
}

const caption = (page: Page, count: number) => page.locator(`.mp-selection-header [aria-label="已选 ${count} 项"]`);

for (const width of [1440, 980]) {
  const height = width === 1440 ? 900 : 720;

  test(`CON-A-2 collections trash action is 移到回收站 everywhere at ${width}`, async ({ page }) => {
    await open(page, width, height, "m7b");
    await signIn(page, 16);
    await createCollection(page, "CONA2", width);
    await addToCollection(page, "海边日记", "CONA2");
    const list = await openCollectionList(page, "CONA2", width);
    await list.getByRole("option", { name: /海边日记/ }).click();
    await expect(page.getByRole("button", { name: "移到回收站" })).toBeVisible();
    await expect(page.getByText("删除云盘原文件")).toHaveCount(0);
    await page.getByRole("button", { name: "移到回收站" }).click();
    const dialog = page.getByRole("dialog");
    await expect(dialog.getByText("将 1 个项目移到回收站，并从所有片单中移除。")).toBeVisible();
    await expect(dialog.getByRole("heading", { name: /移到回收站并从所有片单移除/ })).toBeVisible();
    await expect(dialog.getByRole("button", { name: "移到回收站" })).toBeVisible();
    await dialog.getByRole("button", { name: "取消" }).click();
  });

  test(`CONS-R9 collections header refresh is a 28px icon button at ${width}`, async ({ page }) => {
    await open(page, width, height, "m7b");
    await signIn(page, 16);
    await createCollection(page, "CONR9", width);
    await openCollectionList(page, "CONR9", width);
    const refresh = page.getByRole("button", { name: "刷新", exact: true });
    await expect(refresh).toBeVisible();
    await expect(refresh).toHaveClass(/mp-icon-button--sm/);
    const box = (await refresh.boundingBox())!;
    expect(box.width).toBeGreaterThanOrEqual(26);
    expect(box.width).toBeLessThanOrEqual(30);
    expect(box.height).toBeGreaterThanOrEqual(26);
    expect(box.height).toBeLessThanOrEqual(30);
  });

  test(`CONS-R5 collections Ctrl+A matches 全选 and Delete removes once at ${width}`, async ({ page }) => {
    await open(page, width, height, "m7b");
    await signIn(page, 16);
    await createCollection(page, "CONR5", width);
    for (const name of ["海边日记", "拍摄清单", "配乐参考"]) await addToCollection(page, name, "CONR5");
    const list = await openCollectionList(page, "CONR5", width);
    await expect(list.getByRole("option")).toHaveCount(3);
    await list.getByRole("option").first().click();
    await page.keyboard.press("Control+A");
    await expect(caption(page, 3)).toBeVisible();
    await expect(page.getByRole("button", { name: "取消全选" })).toBeVisible();
    await page.keyboard.press("Delete");
    // Remove runs once (CONS-R6 same contract): all three leave the collection.
    await expect(list.getByRole("option")).toHaveCount(0);
    await expect(page.getByText("这个片单还是空的")).toBeVisible();
  });

  test(`SEL-A03 folder browse badge Shift ranges like body Shift at ${width}`, async ({ page }) => {
    // The showcase fixture's 纪录片 holds only subfolders → never a work → FolderBrowse with ≥3 rows.
    await open(page, width, height, "showcase");
    await page.getByRole("button", { name: "使用 Google 登录" }).click();
    await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
    await expect(page.getByRole("option", { name: /纪录片/ }).first()).toBeVisible();
    await createCollection(page, "SELA03", width);
    await addToCollection(page, "纪录片", "SELA03");
    const list = await openCollectionList(page, "SELA03", width);
    await list.getByRole("option", { name: /纪录片/ }).first().dblclick();
    // The collection list has a first row too: wait for the folder itself, or the first
    // click selects in the old list and opening the folder clears it.
    await expect(page.getByRole("heading", { name: "纪录片", level: 2 })).toBeVisible();
    await expect(list.getByRole("option").first()).toBeVisible();
    const badges = list.getByRole("checkbox");
    // Badge Shift: anchor row 0, Shift row 2 → 3 items in display order.
    await badges.nth(0).click();
    await badges.nth(2).click({ modifiers: ["Shift"] });
    await expect(caption(page, 3)).toBeVisible();
    // Body Shift with the same anchors gives the same count (CONS-R2 icon == body).
    await page.keyboard.press("Escape");
    await expect(caption(page, 3)).toHaveCount(0);
    await badges.nth(0).click();
    await list.getByRole("option").nth(2).click({ modifiers: ["Shift"] });
    await expect(caption(page, 3)).toBeVisible();
  });

  test(`CON-S-5 + CON-R-4 archive shift range, clear, row menu at ${width}`, async ({ page }) => {
    await open(page, width, height, "m5b");
    await page.getByRole("button", { name: "使用 Google 登录" }).click();
    await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
    await page.getByRole("option", { name: /配乐参考\.zip/ }).dblclick();
    const list = page.getByRole("list", { name: "压缩包条目列表" });
    await expect(list.getByRole("listitem")).toHaveCount(4);
    await expect(page.getByText("已选 4 项")).toBeVisible(); // SEL-PR-4 auto default kept
    // Badge toggle then Esc clears (CONS-R3).
    await list.getByRole("listitem").nth(1).getByRole("checkbox").click();
    await expect(page.getByText("已选 3 项")).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(page.getByText("已选 0 项")).toBeVisible();
    // Badge Shift ranges (CON-S-5: icon == body).
    const badges = list.getByRole("checkbox");
    await badges.nth(1).click();
    await badges.nth(3).click({ modifiers: ["Shift"] });
    await expect(page.getByText("已选 3 项")).toBeVisible();
    await page.keyboard.press("Escape");
    await list.getByRole("listitem").nth(1).getByRole("button", { name: /^readme\.txt/ }).click();
    await expect(page.getByText("已选 1 项")).toBeVisible();
    await list.getByRole("listitem").nth(3).getByRole("button", { name: /^video-1\.mp4/ }).click({ modifiers: ["Shift"] });
    await expect(page.getByText("已选 3 项")).toBeVisible();
    // Blank click clears (CONS-R3): the footer counter line is page blank area.
    await page.locator(".mp-archive-loaded-count").click();
    await expect(page.getByText("已选 0 项")).toBeVisible();
    // CON-R-4: right-click an unselected file row → only it selected, menu = existing actions.
    await list.getByRole("listitem").nth(2).click({ button: "right" });
    await expect(page.getByText("已选 1 项")).toBeVisible();
    const menu = page.getByRole("menu", { name: "条目操作" });
    await expect(menu.getByRole("menuitem", { name: "解压" })).toBeVisible();
    await expect(menu.getByRole("menuitem", { name: "打开" })).toHaveCount(0);
    await page.keyboard.press("Escape");
    // Directory row also offers 打开 (same verb as its open button).
    await list.getByRole("listitem").nth(0).click({ button: "right" });
    const dirMenu = page.getByRole("menu", { name: "条目操作" });
    await expect(dirMenu.getByRole("menuitem", { name: "打开" })).toBeVisible();
    await expect(dirMenu.getByRole("menuitem", { name: "解压" })).toBeVisible();
    await dirMenu.getByRole("menuitem", { name: "打开" }).click();
    await expect(page.getByRole("navigation", { name: "压缩包路径" }).getByRole("button", { name: "docs", exact: true })).toBeVisible();
  });
}
