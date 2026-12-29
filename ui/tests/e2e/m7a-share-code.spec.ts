import { expect, test, type Page } from "@playwright/test";

async function signIn(page: Page, shareMode = "") {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  const mode = shareMode ? `&shareMode=${shareMode}` : "";
  await page.goto(`/?scenario=m7a&chrome=hidden&delayMs=0${mode}`);
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
}

async function openShareDialog(page: Page) {
  await page.getByRole("textbox", { name: "搜索云盘文件、文件夹" }).click();
  await page.getByRole("button", { name: "打开分享" }).click();
  const dialog = page.getByRole("dialog", { name: "打开分享" });
  await expect(dialog).toBeVisible();
  return dialog;
}

test("the share-code entry is separate and states it never receives the search keyword", async ({ page }) => {
  await signIn(page);
  await page.getByRole("textbox", { name: "搜索云盘文件、文件夹" }).fill("海边");
  const dialog = await openShareDialog(page);
  // LC-115 R5: both fields stand there at once, and neither holds the search keyword.
  await expect(dialog.getByLabel("分享链接或分享码")).toHaveValue("");
  await expect(dialog.getByLabel("提取码")).toHaveValue("");
  // AC-02: opening the entry itself resolves nothing yet.
  expect(await page.evaluate(() => window.previewShareCalls?.resolve ?? 0)).toBe(0);
});

test("an invalid code keeps the draft, shows a field error and never routes", async ({ page }) => {
  await signIn(page, "not_found");
  const dialog = await openShareDialog(page);
  await dialog.getByLabel("分享码").fill("DEMO-BAD");
  await dialog.getByRole("button", { name: "查看分享" }).click();
  await expect(dialog.getByText("分享码无效或已失效，请检查后重试。")).toBeVisible();
  await expect(dialog.getByLabel("分享码")).toHaveValue("DEMO-BAD");
  await expect(page.getByText("分享链接 · 预览，不会自动转存")).toHaveCount(0);
});

test("passcode_required unlocks inside the same dialog before routing", async ({ page }) => {
  await signIn(page, "passcode");
  const dialog = await openShareDialog(page);
  await dialog.getByLabel("分享码").fill("DEMO-PASS");
  await dialog.getByRole("button", { name: "查看分享" }).click();
  await expect(dialog.getByText("该分享需要提取码")).toBeVisible();
  const passcode = dialog.getByLabel("提取码");
  await expect(passcode).toBeVisible();
  await passcode.fill("2468");
  await dialog.getByRole("button", { name: "查看分享" }).click();
  // Valid: the dialog closes and the shell routes to the M6 155 preview.
  await expect(page.getByText("分享链接 · 预览，不会自动转存")).toBeVisible();
  await expect(dialog).toHaveCount(0);
});

test("a valid code routes to the 155 preview and the save flow completes (desktop smoke parity)", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("/?scenario=m7a&chrome=hidden&delayMs=0");
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
  const dialog = await openShareDialog(page);
  await dialog.getByLabel("分享码").fill("DEMO-155");
  await dialog.getByRole("button", { name: "查看分享" }).click();
  await expect(page.getByText("分享链接 · 预览，不会自动转存")).toBeVisible();
  // Reuse of the M6 preview + transfer-save pipeline from the formal entry.
  await page.getByRole("option", { name: /行程计划/ }).click();
  await page.getByRole("button", { name: "保存到网盘" }).click();
  const picker = page.getByRole("dialog", { name: "保存到网盘" });
  await picker.getByRole("option", { name: /旅行照片/ }).click();
  await picker.getByRole("button", { name: "保存到此处" }).click();
  await expect(page.getByText("已保存到「旅行照片」")).toBeVisible();
  expect(await page.evaluate(() => window.previewShareCalls?.save.length ?? 0)).toBe(1);
});
