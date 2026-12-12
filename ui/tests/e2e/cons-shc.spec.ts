import { expect, test } from "@playwright/test";
import { openM6, sharesNav } from "./m6-helpers";

// Lane SHC — CONS-R2 (my-shares table click semantics) and CONS-R13 (revoke confirm shape).

for (const viewport of [
  { width: 1440, height: 900, tag: "1440x900" },
  { width: 980, height: 720, tag: "980x720" },
]) {
  test.describe(`cons-shc @ ${viewport.tag}`, () => {
    test.beforeEach(async ({ page }) => {
      await page.setViewportSize({ width: viewport.width, height: viewport.height });
      await openM6(page);
      await sharesNav(page).click();
      await expect(page.getByRole("table", { name: "分享列表" }).getByRole("row")).toHaveCount(6);
    });

    test("CONS-R2 plain row click selects one row and keeps 分享详情 closed", async ({ page }) => {
      const rows = page.getByRole("table", { name: "分享列表" }).getByRole("row");
      // The date cell is plain row body (no button inside).
      await rows.nth(2).locator("td").nth(1).click();
      await expect(rows.nth(2)).toHaveAttribute("aria-selected", "true");
      await expect(page.getByRole("dialog", { name: "分享详情" })).toHaveCount(0);
      await expect(page.getByLabel("已选 1 项")).toBeVisible();
      // A plain click elsewhere replaces the single selection.
      await rows.nth(4).locator("td").nth(1).click();
      await expect(rows.nth(2)).toHaveAttribute("aria-selected", "false");
      await expect(rows.nth(4)).toHaveAttribute("aria-selected", "true");
      await expect(page.getByLabel("已选 1 项")).toBeVisible();
      await page.screenshot({ path: `dist/playwright/cons-shc/click-select-${viewport.tag}.png` });
    });

    test("CONS-R2 double-click opens 分享详情 and leaves the selection on the row", async ({ page }) => {
      const rows = page.getByRole("table", { name: "分享列表" }).getByRole("row");
      await rows.nth(1).locator("td").nth(1).dblclick();
      const detail = page.getByRole("dialog", { name: "分享详情" });
      await expect(detail).toBeVisible();
      await expect(rows.nth(1)).toHaveAttribute("aria-selected", "true");
      await expect(page.getByLabel("已选 1 项")).toBeVisible();
      await page.screenshot({ path: `dist/playwright/cons-shc/dblclick-details-${viewport.tag}.png` });
      await detail.getByRole("button", { name: "关闭" }).click();
      await expect(detail).toHaveCount(0);
    });

    test("CONS-R13 the revoke confirm button is the danger-tint secondary", async ({ page }) => {
      const rows = page.getByRole("table", { name: "分享列表" }).getByRole("row");
      await rows.nth(1).getByRole("checkbox").click();
      const bar = page.locator(".mp-selection-bar[data-open=\"true\"]");
      await bar.getByRole("button", { name: "取消分享" }).click();
      const confirm = page.getByRole("dialog", { name: "取消 1 个分享？" });
      await expect(confirm.getByRole("button", { name: "取消分享" })).toHaveClass(/mp-btn--danger-tint/);
      await expect(confirm.getByRole("button", { name: "保留" })).not.toHaveClass(/mp-btn--danger-tint/);
      await page.screenshot({ path: `dist/playwright/cons-shc/revoke-confirm-${viewport.tag}.png` });
      await confirm.getByRole("button", { name: "保留" }).click();
      await expect(confirm).toHaveCount(0);
    });
  });
}
