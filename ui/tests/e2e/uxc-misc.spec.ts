import { expect, test, type Page } from "@playwright/test";

async function signIn(page: Page, scenario: string, width: number) {
  await page.setViewportSize({ width, height: width === 980 ? 700 : 900 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto(`/?scenario=${scenario}&chrome=hidden&delayMs=0`);
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("option").first()).toBeVisible();
}

for (const width of [1440, 980]) {
  test.describe(`${width}px`, () => {
    test("uxc_d_transfer_scope_segments_equal_width", async ({ page }) => {
      await signIn(page, "m5a-uploads", width);
      await page.getByRole("navigation").getByRole("button", { name: "传输", exact: true }).click();
      const group = page.locator(".mp-segmented.mp-transfer-scope");
      await expect(group).toBeVisible();
      await expect(group).not.toHaveClass(/mp-view-toggle/);
      const segments = group.getByRole("button");
      // SCT-1: only what the account can use; this scenario has no cloud downloads.
      await expect(segments).toHaveText(["PC 下载", "本地上传", "刮削"]);
      const boxes = await segments.evaluateAll((elements) => elements.map((element) => {
        const box = element.getBoundingClientRect();
        return { width: box.width, height: box.height };
      }));
      expect(boxes).toHaveLength(3);
      const widths = boxes.map((box) => box.width);
      expect(Math.max(...widths) - Math.min(...widths)).toBeLessThanOrEqual(1);
      for (const box of boxes) {
        expect(box.width).toBeGreaterThanOrEqual(88);
        // CONS-R16 (2026-12-15): the toolbar segmented control is 36 px tall.
        expect(Math.abs(box.height - 36)).toBeLessThanOrEqual(1);
      }
    });

    test("uxc_e_no_visible_login_toast", async ({ page }) => {
      await signIn(page, "normal", width);
      await expect(page.locator(".mp-login-toast")).toHaveCount(0);
      const live = page.locator(".mp-sr-only[aria-live='polite']").filter({ hasText: "已登录" });
      await expect(live).toHaveCount(1);
    });

    test("uxc_g_trash_unknown_cells_use_dash", async ({ page }) => {
      await signIn(page, "m4-writes", width);
      await page.getByRole("navigation").getByRole("button", { name: "回收站", exact: true }).click();
      const row = page.getByRole("option", { name: /未同步元信息\.bin/ });
      await expect(row).toBeVisible();
      const size = row.locator(".mp-list-size");
      const modified = row.locator(".mp-file-row-cell").nth(1);
      await expect(size).toHaveText("—");
      await expect(size).toHaveAttribute("title", "未知");
      await expect(modified).toHaveText("—");
      await expect(modified).toHaveAttribute("title", "未知");
    });
  });
}
