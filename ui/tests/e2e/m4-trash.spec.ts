import { expect, test } from "@playwright/test";
import { openM4, trashNav } from "./m4-helpers";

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
  await page.getByRole("dialog", { name: "永久删除" }).getByRole("button", { name: "永久删除" }).click();
  await expect(row("旧项目")).toHaveCount(0);
});

test("empty binds seven items and requires a second decision after scope changes", async ({ page }) => {
  await openM4(page, "m4-scope-change");
  await trashNav(page).click();
  await page.getByRole("button", { name: "清空回收站", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "清空回收站" });
  await expect(dialog).toContainText("全部 7 项（包括尚未显示的项目），此操作无法撤销。");
  const submit = dialog.getByRole("button", { name: "清空回收站", exact: true });
  await submit.click();
  await expect(dialog).toContainText("全部 8 项（包括尚未显示的项目），此操作无法撤销。");
  await submit.click();
  await expect(page.getByText("回收站为空", { exact: true })).toBeVisible();
});
