import { expect, test, type Page } from "@playwright/test";

async function openM7a(page: Page, width: number) {
  await page.setViewportSize({ width, height: width <= 1120 ? 720 : 900 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("/?scenario=m7a&chrome=hidden&delayMs=0");
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
}

for (const width of [1440, 980]) {
  test(`NAM-3/NAM-4 new-folder and rename hints at ${width}px`, async ({ page }) => {
    await openM7a(page, width);
    if (width <= 1120) {
      await page.getByRole("button", { name: "更多操作", exact: true }).click();
      await page.getByRole("menuitem", { name: "新建文件夹", exact: true }).click();
    } else {
      await page.getByRole("button", { name: "新建文件夹", exact: true }).click();
    }
    const createDialog = page.getByRole("dialog", { name: "新建文件夹" });
    const createInput = createDialog.getByRole("textbox");
    const createButton = createDialog.getByRole("button", { name: "创建" });
    await createInput.fill("旅行照片");
    await expect(createDialog.getByText("此文件夹中已有同名文件夹。")).toBeVisible();
    await expect(createDialog.getByRole("button", { name: "改用建议名称：旅行照片(1)" })).toBeVisible();
    await expect(createButton).toBeDisabled();
    await createInput.press("Enter");
    await expect(createDialog).toBeVisible();
    await createDialog.getByRole("button", { name: "改用建议名称：旅行照片(1)" }).click();
    await expect(createInput).toHaveValue("旅行照片(1)");
    await expect(createDialog.getByText("此文件夹中已有同名文件夹。")).toHaveCount(0);
    await expect(createButton).toBeEnabled();
    await createDialog.getByRole("button", { name: "取消" }).click();
    await expect(createDialog).toHaveCount(0);

    const folder = page.getByRole("option", { name: /旅行照片/ });
    await folder.press("Shift+F10");
    await page.getByRole("menuitem", { name: "重命名" }).click();
    const renameDialog = page.getByRole("dialog", { name: "重命名" });
    const renameInput = renameDialog.getByRole("textbox");
    const renameButton = renameDialog.getByRole("button", { name: "重命名" });
    await renameInput.fill("2026 夏季归档");
    await expect(renameDialog.getByText("此文件夹中已有同名文件夹。")).toBeVisible();
    await expect(renameDialog.getByRole("button", { name: "改用建议名称：2026 夏季归档(1)" })).toBeVisible();
    await expect(renameButton).toBeDisabled();
    await renameInput.press("Enter");
    await expect(renameDialog).toBeVisible();
    await renameDialog.getByRole("button", { name: "改用建议名称：2026 夏季归档(1)" }).click();
    await expect(renameInput).toHaveValue("2026 夏季归档(1)");
    await expect(renameDialog.getByText("此文件夹中已有同名文件夹。")).toHaveCount(0);
    await expect(renameButton).toBeEnabled();
    await renameDialog.getByRole("button", { name: "取消" }).click();
    await expect(renameDialog).toHaveCount(0);
  });
}

test("UIF-R34 a long suggested name stays inside the card", async ({ page }) => {
  await openM7a(page, 1440);
  await page.getByRole("button", { name: "新建文件夹", exact: true }).click();
  const input = page.getByRole("dialog", { name: "新建文件夹" }).getByRole("textbox");
  await input.fill("旅行照片");
  const suggestion = page.getByRole("button", { name: /^改用建议名称/ });
  await suggestion.locator(".mp-text-truncate").evaluate((label) => { label.textContent = "一个名称很长的文件夹".repeat(8); });
  const [button, field] = [await page.locator(".mp-form-field .mp-btn").boundingBox(), await input.boundingBox()];
  expect(button!.width).toBeGreaterThan(300);
  expect(button!.x + button!.width).toBeLessThanOrEqual(field!.x + field!.width + 1);
});
