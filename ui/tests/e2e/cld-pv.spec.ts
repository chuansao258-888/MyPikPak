import { expect, test, type Page } from "@playwright/test";

// CLD-PV e2e (LNK-3/LNK-5 layout): the synthetic cloud port answers
// `linkPreview` so these tests exercise the card, the CLD-09 blockers and the
// switch-off path without any third-party request. Both supported window
// widths must render the same.

const VIEWPORTS = [
  { label: "1440", width: 1440, height: 900 },
  { label: "980", width: 980, height: 900 },
] as const;

async function openMagnetDialog(page: Page, linkPreview: string) {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto(`/?scenario=m7b&delayMs=0&clipboardMagnet=magnet&linkPreview=${linkPreview}`);
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
  const dialog = page.locator(".mp-clipboard-magnet-dialog");
  await expect(dialog).toBeVisible();
  return dialog;
}

for (const viewport of VIEWPORTS) {
  test.describe(`CLD-PV @${viewport.label}`, () => {
    test.use({ viewport: { width: viewport.width, height: viewport.height } });

    test("preview cover, name, size and count appear before saving", async ({ page }) => {
      const dialog = await openMagnetDialog(page, "cover");
      const card = dialog.locator(".mp-clipboard-preview");
      await expect(card).toHaveAttribute("data-phase", "confirm");
      await expect(card.locator(".mp-clipboard-preview-image img")).toHaveAttribute(
        "src",
        /^data:image\//,
      );
      await expect(card).toContainText("演示合集");
      await expect(card).toContainText("3 个文件");
      await expect(dialog).not.toContainText("magnet:?");
      // LNK-3: the title block and the full-width 云下载 button replace the old heading/立即添加.
      await expect(dialog.locator(".mp-clipboard-link-title")).toHaveText("保存到 PikPak");
      await expect(dialog.getByRole("button", { name: "云下载", exact: true })).toBeEnabled();
    });

    test("limited resource disables both add actions with the reason", async ({ page }) => {
      const dialog = await openMagnetDialog(page, "limited");
      // LNK-5: the reason replaces the subtitle; the title becomes 无法保存.
      await expect(dialog.locator(".mp-clipboard-link-title")).toHaveText("无法保存");
      await expect(dialog.locator(".mp-clipboard-link-subtitle")).toHaveText("该资源涉及违规内容，无法保存");
      await expect(dialog.getByRole("button", { name: "云下载", exact: true })).toBeDisabled();
      await expect(dialog.getByRole("button", { name: "高级添加", exact: true })).toBeDisabled();
    });

    test("switch off keeps the plain card", async ({ page }) => {
      const dialog = await openMagnetDialog(page, "off");
      const card = dialog.locator(".mp-clipboard-preview");
      await expect(card).toHaveAttribute("data-cover", "false");
      await expect(card.locator(".mp-clipboard-preview-image img")).toHaveCount(0);
      await expect(card).toContainText("演示磁力链接");
      await expect(card).not.toContainText("3 个文件");
    });
  });
}
