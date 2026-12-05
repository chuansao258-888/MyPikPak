import { expect, test } from "@playwright/test";
import { open, signIn } from "./fe01-geometry-helpers";

const testViewportWidth = Number(process.env.MYPIKPAK_E2E_WIDTH ?? 1440);

test("COL-1 collections assign together, remove and undo without trash", async ({ page }) => {
  await open(page, testViewportWidth, 900, "m7b");
  await signIn(page, 16);
  await page.getByRole("button", { name: "合集", exact: true }).click();
  for (const name of ["演员", "系列"]) {
    await page.getByRole("region", { name: "合集树" }).getByRole("button", { name: "新建合集", exact: true }).click();
    await page.getByRole("textbox", { name: "合集名称" }).fill(name);
    await page.getByRole("textbox", { name: "合集名称" }).press("Enter");
    await expect(page.getByRole("button", { name, exact: true })).toBeVisible();
  }
  await page.getByRole("button", { name: "全部文件", exact: true }).click();
  const item = page.getByRole("option").first();
  const name = (await item.innerText()).split("\n")[0]!.trim();
  await item.click({ button: "right" });
  await page.getByRole("menuitem", { name: "加入合集…" }).click();
  await page.getByRole("checkbox", { name: "演员" }).check();
  await page.getByRole("checkbox", { name: "系列" }).check();
  await page.getByRole("button", { name: "完成" }).click();
  await page.getByRole("button", { name: "合集", exact: true }).click();
  await page.getByRole("button", { name: "演员", exact: true }).click();
  await page.getByRole("option", { name: new RegExp(name) }).click();
  await page.getByRole("button", { name: "移出合集" }).click();
  await page.getByRole("button", { name: "撤销" }).click();
  await expect(page.getByRole("option", { name: new RegExp(name) })).toBeVisible();
  await page.getByRole("option", { name: new RegExp(name) }).click();
  await page.getByRole("button", { name: "移出合集" }).click();
  await page.getByRole("button", { name: "系列", exact: true }).click();
  await page.getByRole("option", { name: new RegExp(name) }).click();
  await page.getByRole("button", { name: "删除云盘原文件" }).click();
  await expect(page.getByRole("dialog").getByRole("button", { name: "移入回收站" })).toBeVisible();
});

test("COL-R10-02 opening a collection folder navigates into it in Files", async ({ page }) => {
  await open(page, testViewportWidth, 900, "m7b");
  await signIn(page, 16);
  await page.getByRole("button", { name: "合集", exact: true }).click();
  await page.getByRole("region", { name: "合集树" }).getByRole("button", { name: "新建合集", exact: true }).click();
  await page.getByRole("textbox", { name: "合集名称" }).fill("片库");
  await page.getByRole("textbox", { name: "合集名称" }).press("Enter");
  await page.getByRole("button", { name: "全部文件", exact: true }).click();
  await page.getByRole("option", { name: /旅行照片/ }).first().click({ button: "right" });
  await page.getByRole("menuitem", { name: "加入合集…" }).click();
  await page.getByRole("checkbox", { name: "片库" }).check();
  await page.getByRole("button", { name: "完成" }).click();
  await page.getByRole("button", { name: "合集", exact: true }).click();
  await page.getByRole("button", { name: "片库", exact: true }).click();
  const travel = page.getByRole("option", { name: /旅行照片/ });
  await travel.click();
  await travel.dblclick();
  await expect(page.getByRole("heading", { name: "旅行照片", exact: true })).toBeVisible();
});

test("COL-R10-06 collection context menu closes on Escape and restores focus", async ({ page }) => {
  await open(page, testViewportWidth, 900, "m7b");
  await signIn(page, 16);
  await page.getByRole("button", { name: "合集", exact: true }).click();
  await page.getByRole("region", { name: "合集树" }).getByRole("button", { name: "新建合集", exact: true }).click();
  await page.getByRole("textbox", { name: "合集名称" }).fill("右键");
  await page.getByRole("textbox", { name: "合集名称" }).press("Enter");
  await page.getByRole("button", { name: "全部文件", exact: true }).click();
  const item = page.getByRole("option").first();
  const name = (await item.innerText()).split("\n")[0]!.trim();
  await item.click({ button: "right" });
  await page.getByRole("menuitem", { name: "加入合集…" }).click();
  await page.getByRole("checkbox", { name: "右键" }).check();
  await page.getByRole("button", { name: "完成" }).click();
  await page.getByRole("button", { name: "合集", exact: true }).click();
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
  test(`COL-UX floating actions and download menu at ${width}`, async ({ page }) => {
    await open(page, width, 900, "m7b");
    await signIn(page, 16);
    await page.getByRole("button", { name: "合集", exact: true }).click();
    const empty = page.locator(".mp-collections-content .mp-collection-empty-content");
    await expect(empty.getByRole("heading", { name: "还没有本地合集" })).toBeVisible();
    await expect(page.locator(".mp-collections-sidebar")).not.toContainText("还没有合集");
    await page.getByRole("region", { name: "合集树" }).getByRole("button", { name: "新建合集", exact: true }).click();
    await page.getByRole("textbox", { name: "合集名称" }).fill("下载测试");
    await page.getByRole("textbox", { name: "合集名称" }).press("Enter");
    await page.getByRole("button", { name: "全部文件", exact: true }).click();
    const item = page.getByRole("option").first();
    const name = (await item.innerText()).split("\n")[0]!.trim();
    await item.click({ button: "right" });
    await page.getByRole("menuitem", { name: "加入合集…" }).click();
    await page.getByRole("checkbox", { name: "下载测试" }).check();
    await page.getByRole("button", { name: "完成" }).click();
    await page.getByRole("button", { name: "合集", exact: true }).click();
    await page.getByRole("button", { name: "下载测试", exact: true }).click();
    const row = page.getByRole("option", { name: new RegExp(name) });
    const before = (await row.boundingBox())!.y;
    await row.click();
    expect((await row.boundingBox())!.y).toBe(before);
    await expect(page.locator('.mp-collections-content .mp-selection-bar[data-open="true"]')).toBeVisible();
    await page.locator('.mp-collections-content .mp-selection-bar').evaluate(async (element) => {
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

for (const width of [1440, 980]) {
  test(`COL-2.2 hierarchy move, keyboard, descendants and breadcrumb at ${width}`, async ({ page }) => {
    await open(page, width, 900, "m7b"); await signIn(page, 16);
    await page.getByRole("button", { name: "合集", exact: true }).click();
    const tree = page.getByRole("tree", { name: "合集树" });
    for (const name of ["层级父项", "移动目标"]) {
      await page.getByRole("region", { name: "合集树" }).getByRole("button", { name: "新建合集", exact: true }).click();
      const input = page.getByRole("textbox", { name: "合集名称" }); await input.fill(name); await input.press("Enter");
    }
    await page.getByRole("button", { name: "层级父项", exact: true }).hover();
    await page.getByRole("button", { name: "层级父项 操作" }).click();
    await page.getByRole("menuitem", { name: "新建子合集" }).click();
    const childInput = page.getByRole("textbox", { name: "合集名称" }); await childInput.fill("待移动子项"); await childInput.press("Enter");
    await page.getByRole("button", { name: "待移动子项", exact: true }).hover();
    await page.getByRole("button", { name: "待移动子项 操作" }).click();
    await page.getByRole("menuitem", { name: "移动到…" }).click();
    const dialog = page.getByRole("dialog"); await dialog.getByLabel("目标合集").selectOption({ label: "移动目标" });
    await dialog.getByRole("button", { name: "移动", exact: true }).click();
    const target = tree.getByRole("treeitem", { name: "移动目标" }); await target.focus(); await target.press("ArrowRight");
    await expect(tree.getByRole("treeitem", { name: "待移动子项" })).toBeFocused();
    await tree.getByRole("treeitem", { name: "待移动子项" }).press("Enter");
    await expect(page.getByRole("navigation", { name: "合集路径" })).toContainText("移动目标");
    await expect(page.getByRole("navigation", { name: "合集路径" })).toContainText("待移动子项");
    await tree.getByRole("treeitem", { name: "移动目标" }).getByRole("button", { name: "移动目标", exact: true }).click();
    await expect(page.getByRole("region", { name: "子合集" })).toBeVisible();
    await page.getByLabel("包含子合集内容").check();
    await expect(page.getByLabel("包含子合集内容")).toBeChecked();
  });
}

for (const width of [1440, 980]) {
  test(`COL-2a delete non-empty collection then undo restores it${width === 980 ? " at 980" : ""}`, async ({ page }) => {
    await open(page, width, 900, "m7b");
    await signIn(page, 16);
    await page.getByRole("button", { name: "合集", exact: true }).click();
    for (const name of ["撤销合集", "顺序合集"]) {
      await page.getByRole("region", { name: "合集树" }).getByRole("button", { name: "新建合集", exact: true }).click();
      const rootInput = page.getByRole("textbox", { name: "合集名称" });
      await rootInput.fill(name); await rootInput.press("Enter");
    }
    await page.getByRole("button", { name: "撤销合集", exact: true }).hover();
    await page.getByRole("button", { name: "撤销合集 操作" }).click();
    await page.getByRole("menuitem", { name: "新建子合集" }).click();
    const childInput = page.getByRole("textbox", { name: "合集名称" });
    await childInput.fill("子合集"); await childInput.press("Enter");
    await page.getByRole("button", { name: "全部文件", exact: true }).click();
    const item = page.getByRole("option").first();
    const itemName = (await item.innerText()).split("\n")[0]!.trim();
    await item.click({ button: "right" });
    await page.getByRole("menuitem", { name: "加入合集…" }).click();
    await page.getByRole("checkbox", { name: "撤销合集" }).check();
    await page.getByRole("button", { name: "完成" }).click();
    await page.getByRole("button", { name: "合集", exact: true }).click();
    const rootOrder = () => page.locator(".mp-collections-sidebar .mp-collection-tree-row").evaluateAll((rows) =>
      rows.filter((row) => (row as HTMLElement).style.paddingLeft === "6px")
        .map((row) => row.querySelector(".mp-collection-tree-name span")?.textContent ?? ""),
    );
    const orderBeforeDelete = await rootOrder();
    await page.getByRole("button", { name: "撤销合集", exact: true }).hover();
    await page.getByRole("button", { name: "撤销合集 操作" }).click();
    await page.getByRole("menuitem", { name: "删除合集" }).click();
    const dialog = page.getByRole("dialog");
    await expect(dialog.getByRole("heading", { name: "删除合集“撤销合集”？" })).toBeVisible();
    await expect(dialog).toContainText("包含 1 个子合集、1 个项目，云盘文件不受影响");
    await dialog.getByRole("button", { name: "删除合集" }).click();
    await page.getByRole("button", { name: "撤销" }).click();
    expect(await rootOrder()).toEqual(orderBeforeDelete);
    await expect(page.getByRole("button", { name: "撤销合集", exact: true })).toBeVisible();
    await page.getByRole("button", { name: "撤销合集", exact: true }).click();
    await expect(page.getByRole("option", { name: new RegExp(itemName) })).toBeVisible();
  });
}
