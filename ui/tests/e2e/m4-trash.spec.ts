import { expect, test } from "@playwright/test";
import { openM4, trashNav } from "./m4-helpers";
import { expectDialogCentred } from "./helpers/dialog";

for (const width of [1440, 980]) {
  test(`ux_04 trash title row: tools, page + selection actions, then summary last; icon capsule; 清空 stays while selected at ${width}px`, async ({ page }) => {
    await openM4(page);
    await page.setViewportSize({ width, height: width === 980 ? 700 : 900 });
    await trashNav(page).click();
    const first = page.getByRole("option").first();
    await expect(first).toBeVisible();
    await first.click();
    const titleRow = page.locator(".mp-content-title-row");
    const bar = page.locator(".mp-selection-bar[data-open='true']");
    const summary = titleRow.locator(".mp-selection-header");
    // TOP-R1: the summary sits in the title row, last (rightmost).
    await expect(summary.getByLabel("已选 1 项")).toBeVisible();
    await expect(summary.getByRole("button", { name: "取消选择" })).toBeVisible();
    // TOP-R2b: the selection actions are appended; 清空回收站 and refresh stay visible.
    await expect(titleRow.getByRole("button", { name: "恢复", exact: true })).toBeVisible();
    await expect(titleRow.getByRole("button", { name: "永久删除", exact: true })).toBeVisible();
    await expect(titleRow.getByRole("button", { name: "永久删除" })).toHaveClass(/mp-btn--danger-tone/);
    await expect(page.getByRole("button", { name: "刷新" })).toBeVisible();
    await expect(page.getByRole("button", { name: "清空回收站", exact: true })).toBeVisible();
    // TOP-R3: the capsule matches 全部文件 (icon-only, same labels).
    await expect(bar.getByLabel("已选 1 项")).toHaveCount(0);
    await expect(bar.locator("button:not(.mp-icon-button)")).toHaveCount(0);
    await expect(bar.getByRole("button", { name: "恢复" })).toBeVisible();
    await expect(bar.getByRole("button", { name: "永久删除" })).toBeVisible();
    // TOP-R2b: 清空回收站 never left; ⊖ only drops the appended selection actions.
    await summary.getByRole("button", { name: "取消选择" }).click();
    const empty = page.getByRole("button", { name: "清空回收站", exact: true });
    await expect(empty).toBeVisible();
    await expect(titleRow.getByRole("button", { name: "恢复", exact: true })).toHaveCount(0);
    await expect(empty).toHaveClass(/mp-btn--secondary/);
    await expect(empty).not.toHaveClass(/danger/);
  });

  test(`TRH last permanent delete shows empty state without reload at ${width}px`, async ({ page }) => {
    await openM4(page);
    await page.setViewportSize({ width, height: width === 980 ? 700 : 900 });
    await trashNav(page).click();

    const rows = page.getByRole("option");
    await expect(rows.first()).toBeVisible();
    while (await rows.count()) {
      const countBefore = await rows.count();
      const row = rows.first();
      await row.hover();
      await row.getByRole("button", { name: /^更多操作/ }).click();
      await page.getByRole("menuitem", { name: "删除", exact: true }).click();
      const dialog = page.getByRole("dialog", { name: "永久删除" });
      await expectDialogCentred(page, dialog);
      await dialog.getByRole("button", { name: "永久删除" }).click();
      await expect(rows).toHaveCount(countBefore - 1);
    }

    await expect(page.getByRole("heading", { name: "回收站为空" })).toBeVisible();
  });

  test(`TRH restoring the final trash item shows empty state without reload at ${width}px`, async ({ page }) => {
    await openM4(page);
    await page.setViewportSize({ width, height: width === 980 ? 700 : 900 });
    await trashNav(page).click();

    const rows = page.getByRole("option");
    await expect(rows.first()).toBeVisible();
    const lastItem = rows.filter({ hasText: "拍摄清单.pdf" });
    await expect(lastItem).toHaveCount(1);
    while (await rows.count() > 1) {
      const countBefore = await rows.count();
      const first = rows.first();
      const row = (await first.innerText()).includes("拍摄清单.pdf") ? rows.nth(1) : first;
      await row.hover();
      await row.getByRole("button", { name: /^更多操作/ }).click();
      await page.getByRole("menuitem", { name: "删除", exact: true }).click();
      const dialog = page.getByRole("dialog", { name: "永久删除" });
      await expectDialogCentred(page, dialog);
      await dialog.getByRole("button", { name: "永久删除" }).click();
      await expect(rows).toHaveCount(countBefore - 1);
    }
    await lastItem.getByRole("button", { name: /^恢复/ }).click();
    await expect(rows).toHaveCount(0);
    await expect(page.getByRole("heading", { name: "回收站为空" })).toBeVisible();
  });
}

test("grid, original restore, missing-parent reselect, and one permanent delete", async ({ page }) => {
  await openM4(page);
  await trashNav(page).click();
  await page.getByRole("button", { name: "网格视图" }).click();
  await expect(page.getByRole("button", { name: "网格视图" })).toHaveAttribute("aria-pressed", "true");
  await page.getByRole("button", { name: "列表视图" }).click();

  const row = (name: string) => page.getByRole("option", { name: new RegExp(name) });
  await row("拍摄清单").getByRole("button", { name: /恢复 拍摄清单/ }).click();
  await expect(row("拍摄清单")).toHaveCount(0);
  await page.getByRole("navigation").getByRole("button", { name: "全部文件" }).click();
  await page.getByRole("option").first().press("End");
  await expect(row("拍摄清单\\(1\\)")).toBeVisible();
  await trashNav(page).click();
  await row("海边日记").getByRole("button", { name: /恢复 海边日记/ }).click();
  await page.getByRole("button", { name: "重新选择位置" }).click();
  await page.getByRole("dialog").getByRole("option", { name: /旅行照片/ }).click();
  await page.getByRole("dialog").getByRole("button", { name: "恢复到此处" }).click();
  await expect(row("海边日记")).toHaveCount(0);
  await row("旧项目").hover();
  await row("旧项目").getByRole("button", { name: "更多操作 旧项目" }).click();
  await page.getByRole("menuitem", { name: "删除", exact: true }).click();
  const permanent = page.getByRole("dialog", { name: "永久删除" });
  await expectDialogCentred(page, permanent);
  await permanent.getByRole("button", { name: "永久删除" }).click();
  await expect(row("旧项目")).toHaveCount(0);
});

test("empty binds seven items and requires a second decision after scope changes", async ({ page }) => {
  await openM4(page, "m4-scope-change");
  await trashNav(page).click();
  await page.getByRole("button", { name: "清空回收站", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "清空回收站" });
  await expectDialogCentred(page, dialog);
  await expect(dialog).toContainText("全部 7 项（包括尚未显示的项目），此操作无法撤销。");
  const submit = dialog.getByRole("button", { name: "清空回收站", exact: true });
  await submit.click();
  await expect(dialog).toContainText("全部 8 项（包括尚未显示的项目），此操作无法撤销。");
  await submit.click();
  await expect(page.getByText("回收站为空", { exact: true })).toBeVisible();
});
