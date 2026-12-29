import { expect, test, type Page } from "@playwright/test";

// LC-115 popup window size (matches crates/desktop/src/limits.rs).
const POPUP_VIEWPORT = { width: 440, height: 520 };

async function openSharePopup(page: Page, kind: string) {
  await page.setViewportSize(POPUP_VIEWPORT);
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto(`/?clipPopup=${kind}`);
}

test("lc115 share popup shows preview and hands over to workspace", async ({ page }) => {
  await openSharePopup(page, "share");
  await expect(page.getByText("夏日旅行")).toBeVisible();
  await expect(page.getByText("128 个文件")).toBeVisible();
  await expect(page.getByText("保存位置")).toBeVisible();
  await expect(page.getByText("Pack From Shared")).toBeVisible();
  await expect(page.getByRole("button", { name: "查看文件" })).toBeEnabled();
  await expect(page.getByRole("button", { name: "转存到网盘" })).toBeEnabled();
  const popupText = (await page.locator("body").textContent()) ?? "";
  expect(popupText).not.toContain("preview-clip1-share-grant");
  expect(popupText).not.toContain("mypikpak.com");
  await page.getByRole("button", { name: "转存到网盘" }).click();
  await expect(page.getByTestId("popup-handed-over")).toBeVisible();
});

test("lc115 share-pass focuses passcode immediately and hands over on Enter", async ({ page }) => {
  await openSharePopup(page, "share-pass");
  const input = page.getByLabel("提取码");
  await expect(input).toBeVisible();
  await expect(input).toBeFocused();
  await expect(page.getByRole("button", { name: "转存到网盘" })).toBeDisabled();

  await input.fill("k7f2");
  await expect(page.getByRole("button", { name: "转存到网盘" })).toBeEnabled();
  await input.press("Enter");
  await expect(page.getByTestId("popup-handed-over")).toBeVisible();
});

test("lc115 share-gone offers only close", async ({ page }) => {
  await openSharePopup(page, "share-gone");
  await expect(page.getByText("分享不可用")).toBeVisible();
  await expect(page.getByText("分享已过期")).toBeVisible();
  await expect(page.getByRole("button", { name: "转存到网盘" })).toHaveCount(0);
  await expect(page.getByRole("button", { name: "查看文件" })).toHaveCount(0);
  const actionButtons = page.locator(".mp-clipboard-card-actions button");
  await expect(actionButtons).toHaveCount(1);
  await expect(actionButtons.first()).toHaveText("关闭");
});

test("lc115 share-saved popup hands over and closes", async ({ page }) => {
  await openSharePopup(page, "share-saved");
  await expect(page.getByText("夏日旅行")).toBeVisible();
  await expect(page.getByRole("button", { name: "转存到网盘" })).toBeEnabled();
  await page.getByRole("button", { name: "转存到网盘" }).click();
  await expect(page.getByTestId("popup-handed-over")).toBeVisible();
});

test("lc115 share-partial popup hands over without waiting", async ({ page }) => {
  await openSharePopup(page, "share-partial");
  await expect(page.getByText("夏日旅行")).toBeVisible();
  await expect(page.getByRole("button", { name: "转存到网盘" })).toBeEnabled();
  await page.getByRole("button", { name: "转存到网盘" }).click();
  await expect(page.getByTestId("popup-handed-over")).toBeVisible();
});

test("lc115 share-unknown popup hands over without waiting", async ({ page }) => {
  await openSharePopup(page, "share-unknown");
  await expect(page.getByText("夏日旅行")).toBeVisible();
  await expect(page.getByRole("button", { name: "转存到网盘" })).toBeEnabled();
  await page.getByRole("button", { name: "转存到网盘" }).click();
  await expect(page.getByTestId("popup-handed-over")).toBeVisible();
});

for (const viewport of [
  { width: 1440, height: 900 },
  { width: 980, height: 720 },
]) {
  test(`lc115 main window share dialog closes immediately and saves at ${viewport.width}x${viewport.height}`, async ({ page }) => {
    await page.setViewportSize(viewport);
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/?scenario=normal&clipboardShare=share&chrome=hidden&delayMs=0");
    await page.getByRole("button", { name: "使用 Google 登录" }).click();
    await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();

    const dialog = page.getByRole("dialog");
    await expect(dialog).toBeVisible();
    await expect(dialog.getByText("夏日旅行")).toBeVisible();
    await expect(dialog.getByText("128 个文件")).toBeVisible();
    await expect(dialog.getByText("保存位置")).toBeVisible();
    const pageText = (await page.locator("body").textContent()) ?? "";
    expect(pageText).not.toContain("preview-clip1-share-grant");
    expect(pageText).not.toContain("mypikpak.com");
    expect(pageText).not.toContain("k7f2");

    await dialog.getByRole("button", { name: "转存到网盘" }).click();
    await expect(page.getByRole("dialog")).toHaveCount(0);
    const toast = page.locator(".mp-toast");
    await expect(toast).toContainText("已保存到「Pack From Shared」", { timeout: 5_000 });
    await expect(toast.getByRole("button", { name: "查看文件夹" })).toBeVisible();
    await toast.getByRole("button", { name: "查看文件夹" }).click();
    await expect(page.getByRole("dialog")).toHaveCount(0);
  });
}
