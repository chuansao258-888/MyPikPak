import { expect, test } from "@playwright/test";
import { open, signIn } from "./fe01-geometry-helpers";

test("COL-1 collections assign together, remove and undo without trash", async ({ page }) => {
  await open(page, 1440, 900, "m7b");
  await signIn(page, 16);
  await page.getByRole("button", { name: "合集", exact: true }).click();
  for (const name of ["演员", "系列"]) {
    await page.getByRole("button", { name: "新建合集", exact: true }).click();
    await page.getByRole("textbox", { name: "合集名称" }).fill(name);
    await page.getByRole("button", { name: "保存" }).click();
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
  await open(page, 1440, 900, "m7b");
  await signIn(page, 16);
  await page.getByRole("button", { name: "合集", exact: true }).click();
  await page.getByRole("button", { name: "新建合集", exact: true }).click();
  await page.getByRole("textbox", { name: "合集名称" }).fill("片库");
  await page.getByRole("button", { name: "保存" }).click();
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
  await open(page, 1440, 900, "m7b");
  await signIn(page, 16);
  await page.getByRole("button", { name: "合集", exact: true }).click();
  await page.getByRole("button", { name: "新建合集", exact: true }).click();
  await page.getByRole("textbox", { name: "合集名称" }).fill("右键");
  await page.getByRole("button", { name: "保存" }).click();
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
    const empty = page.locator(".mp-collections-content .mp-empty-state");
    await expect(empty.getByRole("heading", { name: "还没有本地合集" })).toBeVisible();
    const emptyBox = (await empty.boundingBox())!;
    const contentBox = (await page.locator(".mp-collections-content").boundingBox())!;
    const regionBox = (await page.locator(".mp-collections-content .mp-empty-region").boundingBox())!;
    expect(Math.abs((regionBox.y + regionBox.height) - (contentBox.y + contentBox.height))).toBeLessThanOrEqual(1);
    const iconBox = (await empty.locator(".mp-empty-icon").boundingBox())!;
    expect(Math.abs((iconBox.x + iconBox.width / 2) - (emptyBox.x + emptyBox.width / 2))).toBeLessThanOrEqual(1);
    const svgBox = (await empty.locator(".mp-empty-icon svg").boundingBox())!;
    expect(Math.abs((svgBox.x + svgBox.width / 2) - (emptyBox.x + emptyBox.width / 2))).toBeLessThanOrEqual(1);
    if (width === 1440) await page.screenshot({ path: "C:/Users/guany/AppData/Local/Temp/claude/s/391186380699/scratchpad/col-ux-empty.png" });
    await page.getByRole("button", { name: "新建合集", exact: true }).click();
    await page.getByRole("textbox", { name: "合集名称" }).fill("下载测试");
    await page.getByRole("button", { name: "保存" }).click();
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
    if (width === 1440) await page.screenshot({ path: "C:/Users/guany/AppData/Local/Temp/claude/s/391186380699/scratchpad/col-ux-selected.png" });
    await row.click({ button: "right" });
    await expect(page.getByRole("menuitem", { name: "下载" })).toBeVisible();
    await page.getByRole("menu", { name: "条目操作" }).evaluate(async (element) => {
      await Promise.all(element.getAnimations().map((animation) => animation.finished.catch(() => undefined)));
    });
    if (width === 1440) await page.screenshot({ path: "C:/Users/guany/AppData/Local/Temp/claude/s/391186380699/scratchpad/col-ux-menu.png" });
    await page.getByRole("menuitem", { name: "下载" }).click();
    await expect(page.getByRole("dialog")).toBeVisible();
  });
}
