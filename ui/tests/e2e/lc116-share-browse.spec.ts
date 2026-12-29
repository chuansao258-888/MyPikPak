import { expect, test } from "@playwright/test";

for (const viewport of [
  { width: 1440, height: 900 },
  { width: 980, height: 720 },
]) {
  test(`lc116 share browse, viewer preview and save (${viewport.width}x${viewport.height})`, async ({ page }) => {
    await page.setViewportSize(viewport);
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/?scenario=share-external&chrome=hidden&delayMs=0");

    const folder = page.getByRole("option", { name: /旅行照片/ });
    await expect(folder).toBeVisible();

    await folder.dblclick();
    await expect(page.getByRole("option", { name: /礁石长曝光\.jpg/ })).toBeVisible();

    await page.getByRole("button", { name: "返回文件列表" }).click();
    await expect(page.getByRole("option", { name: /海湾清晨\.jpg/ })).toBeVisible();

    await page.getByRole("button", { name: "保存到网盘" }).click();
    const dialog = page.getByRole("dialog", { name: "保存到网盘" });
    await expect(dialog).toBeVisible();
    await dialog.getByRole("option", { name: "全部文件" }).click();
    await dialog.getByRole("button", { name: "保存到此处" }).click();
    await expect(dialog).toHaveCount(0);

    await page.goto("/viewer.html?scenario=shared-image");
    await expect(page.getByRole("button", { name: "转存" })).toBeVisible();
    await expect(page.getByRole("button", { name: "下载到设备" })).toHaveCount(0);
    await page.getByRole("button", { name: "更多操作" }).click();
    const menu = page.getByRole("menu", { name: "更多操作菜单" });
    await expect(menu.getByRole("menuitem", { name: /分享|星标|详细信息|下载|移动|复制|重命名|回收站/ })).toHaveCount(0);

    await page.goto("/viewer.html?scenario=shared-video");
    await expect(page.getByRole("button", { name: "转存" })).toBeVisible();
    await expect(page.getByRole("button", { name: "外部播放器" })).toHaveCount(0);
  });
}
