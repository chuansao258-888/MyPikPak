import { expect, test, type Page } from "@playwright/test";

// SPC-B04/B05/B06 on the preview adapters: one space sentence, the shortfall
// line before the start, the existing 空间明细 from 查看空间, and one re-read.
const VIEWPORTS = [
  { label: "1440", width: 1440, height: 900 },
  { label: "980", width: 980, height: 720 },
] as const;
const ED2K_BIG =
  "ed2k://|file|big.mkv|75161927680|0123456789abcdef0123456789abcdef|/";

async function signInNearFull(page: Page) {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("/?scenario=quota-near-full&chrome=hidden&delayMs=0");
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
}

const summaryCalls = (page: Page) =>
  page.evaluate(() => window.previewAccountQuota?.calls.getSecuritySummary ?? -1);

for (const viewport of VIEWPORTS) {
  test.describe(`SPC space @${viewport.label}`, () => {
    test.use({ viewport: { width: viewport.width, height: viewport.height } });

    test("spc_b04_b05_b06 cloud dialog keeps unsent links, shows the shortfall and opens quota", async ({ page }) => {
      await signInNearFull(page);
      await page.getByRole("button", { name: "云下载", exact: true }).click();
      const dialog = page.getByRole("dialog", { name: "粘贴链接或打开种子" });
      await expect(dialog).toBeVisible();
      const box = dialog.getByRole("textbox", { name: "下载链接" });

      await box.fill(ED2K_BIG);
      await expect(dialog.getByText("云盘剩余 60.0 GB，可能放不下全部文件。")).toBeVisible();
      await expect(dialog.getByRole("button", { name: "添加 1 个任务" })).toBeEnabled();

      await box.fill("https://example.com/ok\nhttps://example.com/spacefull");
      const before = await summaryCalls(page);
      await expect(dialog.getByRole("button", { name: "添加 2 个任务" })).toBeEnabled();
      await dialog.getByRole("button", { name: "添加 2 个任务" }).click();

      // UX-01: the dialog closes with the press; the lasting notice brings it back with what was not sent.
      await expect(dialog).toHaveCount(0);
      await page.locator(".mp-feedback-region").getByRole("button", { name: "查看", exact: true }).click();
      await expect(dialog.getByText("云盘空间不足，已提交 1 个，1 个未提交")).toBeVisible();
      await expect(box).toHaveValue("https://example.com/spacefull");
      await expect(dialog).toContainText("下载到");
      // ACC-Q01 reads again 1.5 s after the refusal; on a busy computer 3 s were not enough to see it.
      await expect.poll(() => summaryCalls(page), { timeout: 8000 }).toBeGreaterThan(before);

      await dialog.getByRole("button", { name: "查看空间" }).click();
      await expect(page.getByRole("dialog", { name: "传输配额详情" })).toBeVisible();
      await page.keyboard.press("Escape");
      await expect(page.getByRole("dialog", { name: "传输配额详情" })).toHaveCount(0);
    });

    test("spc_b04_b05_share page shows the shortfall, keeps the selection and opens quota", async ({ page }) => {
      await page.emulateMedia({ reducedMotion: "reduce" });
      await page.goto("/?scenario=share-external&chrome=hidden&shareMode=space-full&delayMs=0");
      await expect(page.getByText("分享链接 · 预览，不会自动转存")).toBeVisible();
      const item = page.getByRole("option", { name: /行程计划/ });
      await item.click();
      await expect(item).toHaveAttribute("aria-selected", "true");
      await expect(page.getByText("云盘剩余 60.0 GB，可能放不下全部文件。")).toBeVisible();
      await expect(page.getByRole("button", { name: "保存到网盘" })).toBeEnabled();

      await page.getByRole("button", { name: "保存到网盘" }).click();
      const picker = page.getByRole("dialog", { name: "保存到网盘" });
      await picker.getByRole("option", { name: /旅行照片/ }).click();
      await picker.getByRole("button", { name: "保存到此处" }).click();

      await expect(page.getByText("云盘空间不足，1 项未保存")).toBeVisible();
      await expect(item).toHaveAttribute("aria-selected", "true");
      await page.getByRole("button", { name: "查看空间" }).click();
      await expect(page.getByRole("dialog", { name: "传输配额详情" })).toBeVisible();
      await page.keyboard.press("Escape");
      await expect(page.getByRole("dialog", { name: "传输配额详情" })).toHaveCount(0);
      await expect(page.getByText("云盘空间不足，1 项未保存")).toHaveCount(1);
    });
  });
}
