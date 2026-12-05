import { expect, test } from "@playwright/test";
import { open } from "./fe01-geometry-helpers";

for (const width of [1440, 980]) {
  test(`DUP-04..09 duplicate entry points, review, trash and undo (${width}px)`, async ({ page }) => {
    test.setTimeout(45_000);
    await open(page, width, 700, "duplicates");
    await page.getByRole("button", { name: "使用 Google 登录" }).click({ timeout: 5_000 });
    await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible({ timeout: 5_000 });

    await page.getByRole("button", { name: "清理空间" }).click({ timeout: 5_000 });
    await page.getByRole("menuitem", { name: "查找重复文件" }).click({ timeout: 5_000 });
    await expect(page.getByRole("heading", { name: "重复文件" })).toBeVisible({ timeout: 5_000 });
    const keepButtons = page.getByRole("button", { name: "保留这一份" });
    await expect(keepButtons).toHaveCount(4, { timeout: 5_000 });
    await expect(keepButtons.first()).toHaveAttribute("aria-pressed", "true");
    await page.getByRole("button", { name: "移入回收站" }).click({ timeout: 5_000 });
    const dialog = page.getByRole("dialog");
    await expect(dialog.getByRole("heading", { name: /将 2 个重复文件移入回收站/ })).toBeVisible({ timeout: 5_000 });
    await dialog.getByRole("button", { name: "移入回收站" }).click({ timeout: 5_000 });
    await expect(page.getByText(/已移入回收站 2 个/)).toBeVisible({ timeout: 5_000 });
    await page.getByRole("button", { name: "撤销" }).click({ timeout: 5_000 });
    await expect(page.getByText("共 2 组 · 可释放 12.0 MB")).toBeVisible({ timeout: 5_000 });

    await page.getByRole("button", { name: "返回" }).click({ timeout: 5_000 });
    await page.getByRole("option", { name: /旅行照片/ }).click({ button: "right", timeout: 5_000 });
    await page.getByRole("menuitem", { name: "在此文件夹中查重" }).click({ timeout: 5_000 });
    await expect(page.getByRole("heading", { name: "重复文件" })).toBeVisible({ timeout: 5_000 });
    await expect(page.getByText("旅行原片.jpg")).toBeVisible({ timeout: 5_000 });
    await page.getByRole("button", { name: "返回" }).click({ timeout: 5_000 });

    const first = page.getByRole("option", { name: /重复视频 A.mp4/ });
    const second = page.getByRole("option", { name: /重复视频 B.mp4/ });
    await first.click({ timeout: 5_000 });
    await second.click({ modifiers: ["Control"], timeout: 5_000 });
    await expect(page.getByText("已选 2 项")).toBeVisible({ timeout: 5_000 });
    await page.getByRole("button", { name: "查找重复" }).click({ timeout: 5_000 });
    await expect(page.getByRole("heading", { name: "重复文件" })).toBeVisible({ timeout: 5_000 });
    await expect(page.getByRole("region", { name: "重复文件" }).getByText("重复视频 A.mp4")).toBeVisible({ timeout: 5_000 });
  });
}
