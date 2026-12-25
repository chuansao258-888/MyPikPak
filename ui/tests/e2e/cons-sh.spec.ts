import { expect, test, type Page } from "@playwright/test";
import { openM6, sharesNav } from "./m6-helpers";

// Lane S (my shares) — CONS-R2/R4/R5/R6/R7/R8/R9/R10 across both design viewports.

async function openShares(page: Page, mode = "") {
  await openM6(page, mode);
  await sharesNav(page).click();
  const table = page.getByRole("table", { name: "分享列表" });
  await expect(table.getByRole("row")).toHaveCount(6);
  return table;
}

for (const viewport of [
  { width: 1440, height: 900, tag: "1440x900" },
  { width: 980, height: 720, tag: "980x720" },
]) {
  test.describe(`cons-sh @ ${viewport.tag}`, () => {
    test("CON-R-1 rows are keyboard operable (tabindex, arrows, Space, Ctrl+A, Delete, Esc)", async ({ page }) => {
      await page.setViewportSize({ width: viewport.width, height: viewport.height });
      const table = await openShares(page);
      const rows = table.getByRole("row");
      await expect(rows.nth(1)).toHaveAttribute("tabindex", "0");
      await expect(rows.nth(1)).toHaveAttribute("aria-selected", "false");
      await rows.nth(1).focus();
      await expect(rows.nth(1)).toBeFocused();
      // Arrow keys move the row focus.
      await page.keyboard.press("ArrowDown");
      await expect(rows.nth(2)).toBeFocused();
      // Space toggles the focused row.
      await page.keyboard.press("Space");
      await expect(rows.nth(2)).toHaveAttribute("aria-selected", "true");
      await expect(page.getByLabel("已选 1 项")).toBeVisible();
      // Esc clears the selection.
      await page.keyboard.press("Escape");
      await expect(rows.nth(2)).toHaveAttribute("aria-selected", "false");
      await expect(page.getByLabel(/已选/)).toHaveCount(0);
      // Ctrl+A matches the 全选 button scope (every loaded row).
      await page.keyboard.press("Control+a");
      await expect(page.getByLabel("已选 5 项")).toBeVisible();
      // Delete opens the same T4 confirm as the bottom bar, with the 取消分享 verb.
      await page.keyboard.press("Delete");
      const confirm = page.getByRole("dialog", { name: "取消 5 个分享？" });
      await expect(confirm).toBeVisible();
      await confirm.getByRole("button", { name: "保留" }).click();
      await expect(confirm).toHaveCount(0);
    });

    test("SEL-A02 row cell right-click gives the row menu; blank right-click only refreshes", async ({ page }) => {
      await page.setViewportSize({ width: viewport.width, height: viewport.height });
      const table = await openShares(page);
      const rows = table.getByRole("row");
      await rows.nth(1).getByRole("checkbox").click();
      await rows.nth(2).getByRole("checkbox").click();
      await expect(page.getByLabel("已选 2 项")).toBeVisible();
      // Right-click a non-button cell of a selected row: selection stays, bulk menu appears.
      await rows.nth(2).locator("td").nth(2).click({ button: "right" });
      const menu = page.getByRole("menu", { name: "分享操作" });
      await expect(menu.getByRole("menuitem", { name: "复制链接" })).toBeVisible();
      await expect(menu.getByRole("menuitem", { name: "取消分享" })).toBeVisible();
      await expect(page.getByLabel("已选 2 项")).toBeVisible();
      // Right-click an unselected row narrows the selection to that row.
      await rows.nth(4).locator("td").nth(1).click({ button: "right" });
      await expect(page.getByLabel("已选 1 项")).toBeVisible();
      await page.keyboard.press("Escape");
      // Real blank space below the table canvas: only the page menu; since RCM-4 (round 015) it keeps the selection.
      const blank = await table.evaluate((node) => {
        const box = node.closest<HTMLElement>(".mp-share-table-wrap")!.getBoundingClientRect();
        // Below the last row, right of the centred floating action bar.
        return { x: Math.round(box.right - 40), y: Math.min(Math.round(box.bottom + 40), window.innerHeight - 80) };
      });
      await page.mouse.click(blank.x, blank.y, { button: "right" });
      const blankMenu = page.getByRole("menu", { name: "分享空白处操作" });
      await expect(blankMenu.getByRole("menuitem", { name: "刷新" })).toBeVisible();
      await expect(blankMenu.getByRole("menuitem", { name: "取消分享" })).toHaveCount(0);
      await page.keyboard.press("Escape");
      await expect(blankMenu).toHaveCount(0);
      await expect(page.getByLabel("已选 1 项")).toBeVisible();
    });

    test("SEL-A03 Shift on the badge extends the range exactly like Shift on the body", async ({ page }) => {
      await page.setViewportSize({ width: viewport.width, height: viewport.height });
      const table = await openShares(page);
      const rows = table.getByRole("row");
      await rows.nth(1).getByRole("checkbox").click();
      await rows.nth(3).getByRole("checkbox").click({ modifiers: ["Shift"] });
      await expect(page.getByLabel("已选 3 项")).toBeVisible();
      await page.locator(".mp-selection-header").getByRole("button", { name: "取消选择" }).click();
      // Body path: ctrl-click anchors without opening details; shift-click spans the rows.
      await rows.nth(1).click({ modifiers: ["Control"] });
      await rows.nth(3).click({ modifiers: ["Shift"] });
      await expect(page.getByLabel("已选 3 项")).toBeVisible();
    });

    test("SEL-A06 + CON-P-3 one verb 取消分享; optimistic hide and rollback on failure", async ({ page }) => {
      await page.setViewportSize({ width: viewport.width, height: viewport.height });
      const table = await openShares(page, "reconfirm");
      const target = table.getByRole("row").filter({ hasText: "海边日记.mp4" });
      await target.getByRole("button", { name: /^更多操作 海边日记/ }).click();
      await page.getByRole("menu", { name: "分享操作" }).getByRole("menuitem", { name: "取消分享" }).click();
      const confirm = page.getByRole("dialog", { name: "取消 1 个分享？" });
      await expect(confirm.getByText("取消后原链接失效；源文件不受影响。")).toBeVisible();
      await expect(confirm.getByText(/撤销/)).toHaveCount(0);
      await confirm.getByRole("button", { name: "取消分享" }).click();
      // reconfirm mode: the first attempt fails with an invalidated token; UX-01 rolls the
      // row back in-page (same-frame hide is proven by the unit lane test with a held promise).
      await expect(confirm.getByText("取消分享的确认已失效，请重新确认。")).toBeVisible();
      await expect(target).toBeVisible();
      await expect(target.getByRole("button", { name: /^更多操作 海边日记/ })).toBeVisible();
      // Renew the token and finish: the confirmed rows disappear and the copy uses 取消分享.
      await confirm.getByRole("button", { name: "取消分享" }).click();
      await confirm.getByRole("button", { name: "取消分享" }).click();
      await expect(target).toHaveCount(0);
      await expect(page.locator(".mp-toast-text", { hasText: "已取消分享" })).toBeVisible();
    });

    test("CONS-R9 the shares refresh control is the 28px sm icon button", async ({ page }) => {
      await page.setViewportSize({ width: viewport.width, height: viewport.height });
      await openShares(page);
      const box = (await page.getByRole("button", { name: "刷新", exact: true }).boundingBox())!;
      expect(Math.round(box.width)).toBeLessThanOrEqual(30);
      expect(Math.round(box.height)).toBeLessThanOrEqual(30);
    });

    test("CONS-R10 append failure keeps the rows and shows an inline 重试", async ({ page }) => {
      await page.setViewportSize({ width: viewport.width, height: viewport.height });
      await openM6(page, "append-error");
      await sharesNav(page).click();
      const table = page.getByRole("table", { name: "分享列表" });
      await expect(table.getByRole("row")).toHaveCount(3);
      const notice = page.getByRole("alert");
      await expect(notice.getByText("加载下一页失败，已保留当前条目。")).toBeVisible();
      await notice.getByRole("button", { name: "重试", exact: true }).click();
      await expect(table.getByRole("row")).toHaveCount(6);
    });
  });
}
