import { expect, test, type Page } from "@playwright/test";

// LC-115 popup window size (matches crates/desktop/src/limits.rs).
const POPUP_VIEWPORT = { width: 440, height: 520 };

async function openSharePopup(page: Page, kind: string) {
  await page.setViewportSize(POPUP_VIEWPORT);
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto(`/?clipPopup=${kind}`);
}

test("lc115 share popup shows preview and saves into Pack From Shared", async ({ page }) => {
  await openSharePopup(page, "share");
  await expect(page.getByText("夏日旅行")).toBeVisible();
  await expect(page.getByText("128 个文件")).toBeVisible();
  await expect(page.getByRole("button", { name: "转存到网盘" })).toBeEnabled();
  await page.getByRole("button", { name: "转存到网盘" }).click();
  await expect(page.getByText("已保存到「Pack From Shared」")).toBeVisible();
  await expect(page.getByRole("button", { name: "查看文件夹" })).toBeVisible();
});

test("lc115 share-pass focuses passcode immediately, shows wrong error and saves on Enter", async ({ page }) => {
  await openSharePopup(page, "share-pass");
  const input = page.getByLabel("提取码");
  await expect(input).toBeVisible();
  await expect(input).toBeFocused();
  await expect(page.getByRole("button", { name: "转存到网盘" })).toBeDisabled();

  await input.fill("bad1");
  await input.press("Enter");
  await expect(page.getByText("提取码不正确，请重新输入")).toBeVisible();
  await expect(input).toHaveValue("bad1");
  await expect(input).toBeFocused();

  await input.fill("k7f2");
  await input.press("Enter");
  await expect(page.getByText("已保存到「Pack From Shared」")).toBeVisible();
});

test("lc115 share-gone offers only close", async ({ page }) => {
  await openSharePopup(page, "share-gone");
  await expect(page.getByText("分享不可用")).toBeVisible();
  await expect(page.getByText("分享已过期")).toBeVisible();
  const actionButtons = page.locator(".mp-clipboard-card-actions button");
  await expect(actionButtons).toHaveCount(1);
  await expect(actionButtons.first()).toHaveText("关闭");
});

test("lc115 share-saved popup completes saving", async ({ page }) => {
  await openSharePopup(page, "share-saved");
  await expect(page.getByText("夏日旅行")).toBeVisible();
  await page.getByRole("button", { name: "转存到网盘" }).click();
  await expect(page.getByText("已保存到「Pack From Shared」")).toBeVisible();
  await expect(page.getByRole("button", { name: "查看文件夹" })).toBeVisible();
});

test("lc115 share-partial names both counts and stays open without countdown", async ({ page }) => {
  await openSharePopup(page, "share-partial");
  await expect(page.getByText("夏日旅行")).toBeVisible();
  await page.getByRole("button", { name: "转存到网盘" }).click();
  await expect(page.getByText("已保存 2 项，1 项没有保存")).toBeVisible();
  await expect(page.getByRole("button", { name: "查看文件夹" })).toBeVisible();
  const actionButtons = page.locator(".mp-clipboard-card-actions button");
  await expect(actionButtons.nth(1)).toHaveText("关闭");
});

test("lc115 share-unknown asks to check folder and offers no retry", async ({ page }) => {
  await openSharePopup(page, "share-unknown");
  await expect(page.getByText("夏日旅行")).toBeVisible();
  await page.getByRole("button", { name: "转存到网盘" }).click();
  await expect(page.getByText("不确定是否已保存")).toBeVisible();
  await expect(page.getByText("请先到「Pack From Shared」看一下")).toBeVisible();
  await expect(page.getByRole("button", { name: "重试" })).toHaveCount(0);
  await expect(page.getByRole("button", { name: "查看文件夹" })).toBeVisible();
  await expect(page.locator(".mp-clipboard-card-actions button").nth(1)).toHaveText("关闭");
});

for (const viewport of [
  { width: 1440, height: 900 },
  { width: 980, height: 720 },
]) {
  test(`lc115 main window share dialog saves and closes at ${viewport.width}x${viewport.height}`, async ({ page }) => {
    await page.setViewportSize(viewport);
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/?scenario=normal&clipboardShare=share&chrome=hidden&delayMs=0");
    await page.getByRole("button", { name: "使用 Google 登录" }).click();
    await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();

    const dialog = page.getByRole("dialog");
    await expect(dialog).toBeVisible();
    await expect(dialog.getByText("夏日旅行")).toBeVisible();
    await expect(dialog.getByText("128 个文件")).toBeVisible();
    const pageText = (await page.locator("body").textContent()) ?? "";
    expect(pageText).not.toContain("preview-clip1-share-grant");
    expect(pageText).not.toContain("mypikpak.com");
    expect(pageText).not.toContain("k7f2");

    await dialog.getByRole("button", { name: "转存到网盘" }).click();
    await expect(dialog.getByText("已保存到「Pack From Shared」")).toBeVisible();
    await dialog.getByRole("button", { name: "查看文件夹" }).click();
    await expect(page.getByRole("dialog")).toHaveCount(0);
  });
}
