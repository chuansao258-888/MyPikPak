import { expect, test } from "@playwright/test";
import { openM4 } from "./m4-helpers";

test("create conflict retains draft, suggestion fills, and success stays in the current directory", async ({ page }) => {
  await openM4(page);
  await page.getByRole("button", { name: "新建文件夹", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "新建文件夹" });
  const input = dialog.getByRole("textbox");
  const submit = dialog.getByRole("button", { name: "创建" });
  await input.fill("a/b");
  await expect(submit).toBeDisabled();
  await input.fill("旅行照片");
  await submit.click();
  await expect(dialog.getByText("此文件夹中已有同名文件夹。")).toBeVisible();
  await expect(submit).toBeDisabled();
  await expect(input).toHaveValue("旅行照片");
  await dialog.getByRole("button", { name: "改用建议名称：旅行照片(1)" }).click();
  await expect(input).toHaveValue("旅行照片(1)");
  await expect(dialog.getByText("此文件夹中已有同名文件夹。")).toHaveCount(0);
  await expect(submit).toBeEnabled();
  await expect(dialog).toBeVisible();
  await submit.click();
  await expect(dialog).toHaveCount(0);
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
  await expect(page.getByRole("navigation", { name: "目录路径" })).toHaveCount(0);
  const created = page.getByRole("option", { name: /旅行照片\(1\)/ });
  await expect(created).toBeVisible();
  await created.dblclick();
  await expect(page.getByRole("heading", { name: "旅行照片(1)" })).toBeVisible();
  await expect(page.getByText("此文件夹为空", { exact: true })).toBeVisible();
});

test("renames and stars in place, and Delete moves to trash with undo", async ({ page }) => {
  await openM4(page);
  const folder = page.getByRole("option", { name: /旅行照片/ });
  await folder.press("Shift+F10");
  await page.getByRole("menuitem", { name: "重命名" }).click();
  const dialog = page.getByRole("dialog", { name: "重命名" });
  await dialog.getByRole("textbox").fill("新旅行");
  await dialog.getByRole("button", { name: "重命名" }).click();
  const renamed = page.getByRole("option", { name: /新旅行/ });
  await expect(renamed).toBeVisible();
  await renamed.press("Shift+F10");
  await page.getByRole("menuitem", { name: "加星标" }).click();
  await expect(renamed.getByLabel("已加星标")).toBeVisible();
  await expect(page.getByText("已加星标", { exact: true })).toHaveCount(0);
  await renamed.click();
  await renamed.press("Delete");
  await expect(page.getByRole("button", { name: "撤销", exact: true })).toBeVisible();
  await expect(renamed).toHaveCount(0);
});

test("creation exposes a new directory load failure and retry", async ({ page }) => {
  await openM4(page, "m4-create-load-fail");
  await page.getByRole("button", { name: "新建文件夹", exact: true }).click();
  const dialog = page.getByRole("dialog");
  await dialog.getByRole("textbox").fill("重试目录");
  await dialog.getByRole("button", { name: "创建" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
  const created = page.getByRole("option", { name: /重试目录/ });
  await expect(created).toBeVisible();
  await created.dblclick();
  await expect(page.getByRole("heading", { name: "重试目录" })).toBeVisible();
  await page.getByRole("button", { name: "重试", exact: true }).click();
  await expect(page.getByText("此文件夹为空", { exact: true })).toBeVisible();
});

for (const width of [1440, 980]) {
  test(`BRW-B24 create folder stays in current directory at ${width}px`, async ({ page }) => {
    await openM4(page, "m4-writes", "&writeDelayMs=1500");
    if (width !== 1440) await page.setViewportSize({ width, height: 720 });
    await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
    if (width < 1000) {
      await page.getByRole("button", { name: "更多操作", exact: true }).click();
      await page.getByRole("menuitem", { name: "新建文件夹", exact: true }).click();
    } else {
      await page.getByRole("button", { name: "新建文件夹", exact: true }).click();
    }
    const dialog = page.getByRole("dialog", { name: "新建文件夹" });
    await dialog.getByRole("textbox").fill("新建目录");
    await dialog.getByRole("button", { name: "创建" }).click();
    const pending = page.getByRole("option", { name: /新建目录/ });
    await expect(pending).toHaveAttribute("data-entry-id", /^pending:/, { timeout: 500 });
    await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
    await expect(page.getByRole("navigation", { name: "目录路径" })).toHaveCount(0);
    const settled = page.getByRole("option", { name: /新建目录/ });
    await expect(settled).toHaveAttribute("data-entry-id", /^preview-new-/, { timeout: 3000 });
    await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
    await expect(page.getByRole("navigation", { name: "目录路径" })).toHaveCount(0);
    await settled.dblclick();
    await expect(page.getByRole("heading", { name: "新建目录", exact: true })).toBeVisible();
    const crumbs = page.getByRole("navigation", { name: "目录路径" });
    await expect(crumbs.locator('[aria-current="location"]')).toHaveText("新建目录");
  });
}
