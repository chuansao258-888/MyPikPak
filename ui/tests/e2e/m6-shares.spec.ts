import { expect, test } from "@playwright/test";
import { chooseExpiration, openM6, sharesNav } from "./m6-helpers";
import { expectDialogCentred } from "./helpers/dialog";

const SIZES = [
  { width: 1440, height: 900, tag: "1440" },
  { width: 980, height: 720, tag: "980" },
] as const;

test("fb_1a_no_item_count_under_titles; list, details edit and renewed revoke confirmation", async ({ page }) => {
  await openM6(page, "reconfirm");
  await sharesNav(page).click();
  await expect(page.locator(".mp-page-meta")).toHaveCount(0);
  const table = page.getByRole("table", { name: "分享列表" });
  await expect(table.getByRole("row")).toHaveCount(6);
  await expect(table.getByText("已取消分享", { exact: true })).toBeVisible();
  await page.getByRole("button", { name: "已过期 2" }).click();
  await expect(table.getByRole("row")).toHaveCount(3);
  await page.getByRole("button", { name: "全部 5" }).click();
  const name = table.getByRole("row").filter({ hasText: "海边日记.mp4" })
    .getByRole("button", { name: /^海边日记/ });
  await name.dblclick(); // CONS-R2: double-click opens 分享详情, a single click selects
  const detail = page.getByRole("dialog", { name: "分享详情" });
  await expect(detail).toBeVisible();
  await expectDialogCentred(page, detail);
  await detail.getByRole("button", { name: "修改" }).click();
  await chooseExpiration(page, detail, "14天");
  await expect(detail.getByText("已更新有效期")).toBeVisible();
  await expect(detail.getByRole("button", { name: "保存有效期" })).toHaveCount(0);
  await expect(detail.getByText("14 天后过期").first()).toBeVisible();
  await detail.getByRole("button", { name: "取消分享" }).click();
  // CONS-R8 (SEL-A06): one verb 取消分享 in title, body, confirm button and feedback.
  const confirm = page.getByRole("dialog", { name: "取消 1 个分享？" });
  await expectDialogCentred(page, confirm);
  await expect(confirm.getByText("取消后原链接失效；源文件不受影响。")).toBeVisible();
  await confirm.getByRole("button", { name: "取消分享" }).click();
  await expect(confirm.getByText("取消分享的确认已失效，请重新确认。")).toBeVisible();
  await confirm.getByRole("button", { name: "取消分享" }).click();
  await confirm.getByRole("button", { name: "取消分享" }).click();
  await expect(page.locator(".mp-toast-text", { hasText: "已取消分享" })).toBeVisible();
  await expect(name).toHaveCount(0);
  await expect(page.getByRole("button", { name: "全部 4" })).toBeVisible();
  await expect(page.getByText("来自分享的文件")).toHaveCount(0);
});

test("append errors use explicit retry and retain first-page rows", async ({ page }) => {
  await openM6(page, "append-error");
  await sharesNav(page).click();
  await expect(page.getByRole("row")).toHaveCount(3);
  // CONS-R10: the append-failure retry button label is the shared 重试.
  await page.getByRole("button", { name: "重试", exact: true }).click();
  await expect(page.getByRole("row")).toHaveCount(6);
});

test("UX-01: navigation indicator stays over the active item after resizing from 1440 to 980", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await openM6(page);
  const shares = sharesNav(page);
  await shares.click();
  const nav = page.locator("nav.mp-nav-list");
  await page.setViewportSize({ width: 980, height: 700 });
  const active = nav.locator('[aria-current="page"]');
  const plate = nav.locator(".mp-nav-indicator");
  await expect.poll(async () => active.evaluate((item) => {
    const indicator = item.closest("nav.mp-nav-list")?.querySelector<HTMLElement>(".mp-nav-indicator");
    if (!indicator) return false;
    const itemBox = item.getBoundingClientRect();
    const plateBox = indicator.getBoundingClientRect();
    return plateBox.top < itemBox.bottom && plateBox.bottom > itemBox.top
      && plateBox.left < itemBox.right && plateBox.right > itemBox.left;
  })).toBe(true);
  await expect(plate).toBeVisible();
});

test("shr_ui_r1_detail_centred", async ({ page }) => {
  await openM6(page);
  await sharesNav(page).click();
  const table = page.getByRole("table", { name: "分享列表" });
  await expect(table.getByText("永久有效")).toBeVisible();
  for (const size of SIZES) {
    await page.setViewportSize({ width: size.width, height: size.height });
    // CONS-R2: rows open 分享详情 on double-click (plain click only selects).
    await table.getByRole("row").filter({ hasText: "海边日记.mp4" }).dblclick();
    const detail = page.getByRole("dialog", { name: "分享详情" });
    await expect(detail.getByText("查看分享文件")).toBeVisible();
    const drift = await detail.evaluate((node) => {
      const box = node.getBoundingClientRect();
      return Math.abs(box.left + box.width / 2 - window.innerWidth / 2);
    });
    expect(drift, `centre drift at ${size.width}`).toBeLessThanOrEqual(1);
    await page.screenshot({ path: `dist/playwright/shr-ui/detail-centred-${size.tag}.png` });
    await detail.getByRole("button", { name: "关闭" }).click();
    await expect(detail).toHaveCount(0);
  }
});

test("shr_ui_r2_r4_r5_detail_parity", async ({ page }) => {
  for (const size of SIZES) {
    await openM6(page);
    await sharesNav(page).click();
    await page.setViewportSize({ width: size.width, height: size.height });
    const table = page.getByRole("table", { name: "分享列表" });
    // CONS-R2: double-click opens the details dialog.
    await table.getByRole("row").filter({ hasText: "海边日记.mp4" }).dblclick();
    const detail = page.getByRole("dialog", { name: "分享详情" });
    // R1: no ✕; the panel hugs its content instead of the old 623.6px frame.
    await expect(detail.locator(".mp-detail-close")).toHaveCount(0);
    const height = (await detail.boundingBox())!.height;
    expect(height).toBeLessThan(600);
    // R2: hero shows the status words and the external-view link.
    await expect(detail.locator(".mp-share-hero-status")).toHaveText("永久有效");
    await expect(detail.getByRole("link", { name: "查看分享文件" })).toHaveCount(0);
    await expect(detail.getByRole("button", { name: "查看分享文件" })).toBeVisible();
    // R3: the stats strip.
    await expect(detail.locator(".mp-share-stats > div")).toHaveCount(3);
    // R4: no rtl link rendering and no input clipping.
    await expect(detail.locator('[dir="rtl"]')).toHaveCount(0);
    await expect(detail.locator("input.mp-share-link")).toHaveCount(0);
    // R4: picking a new 有效期 saves immediately; no 保存有效期 button.
    await expect(detail.getByRole("button", { name: "保存有效期" })).toHaveCount(0);
    await detail.getByRole("button", { name: "修改" }).click();
    await chooseExpiration(page, detail, "7天");
    await expect(detail.getByText("已更新有效期")).toBeVisible();
    await expect(detail.getByText("7 天后过期").first()).toBeVisible();
    // R5: footer = 取消分享 leading … 关闭 + primary 复制链接.
    const footer = detail.locator(".mp-dialog-footer");
    await expect(footer.locator("button")).toHaveText(["取消分享", "关闭", "复制链接"]);
    await expect(footer.getByRole("button", { name: "取消分享" })).toHaveClass(/mp-btn--danger-tint/);
    // R2: 查看分享文件 opens the existing ExternalSharePage resolve flow for this URL.
    await detail.getByRole("button", { name: "查看分享文件" }).click();
    await expect(page.getByText("行程计划.pdf")).toBeVisible();
    await page.getByRole("button", { name: "返回文件列表" }).click();
    await table.getByRole("row").filter({ hasText: "海边日记.mp4" }).dblclick();
    await detail.getByRole("button", { name: "关闭" }).click();
    await expect(detail).toHaveCount(0);
  }
});

test("shr_ui_r6_r7_list_selection_and_status_words", async ({ page }) => {
  await openM6(page);
  await sharesNav(page).click();
  const table = page.getByRole("table", { name: "分享列表" });
  await expect(table.getByRole("row")).toHaveCount(6);
  for (const size of SIZES) {
    await page.setViewportSize({ width: size.width, height: size.height });
    // R8: 修改时间 dropped; R7 status wording.
    await expect(table.getByRole("columnheader", { name: "修改时间" })).toHaveCount(0);
    for (const word of ["永久有效", "4 天后过期", "分享已过期", "已取消分享"]) {
      await expect(table.getByText(word, { exact: true }).first(), `${word} at ${size.width}`).toBeVisible();
    }
    // SEL-R2: the superseded header checkbox is gone; the group toggle is a header button
    // that changes the real selection in both directions (5 loaded shares in 全部).
    await expect(table.getByRole("row").first().getByRole("checkbox")).toHaveCount(0);
    const rows = table.getByRole("row");
    await rows.nth(1).getByRole("checkbox").click();
    await rows.nth(3).getByRole("checkbox").click();
    await expect(page.getByLabel("已选 2 项")).toBeVisible();
    const selectAll = page.getByRole("button", { name: "全选", exact: true });
    await expect(selectAll).toBeVisible();
    await selectAll.click();
    await expect(page.getByLabel("已选 5 项")).toBeVisible();
    const deselectAll = page.getByRole("button", { name: "取消全选", exact: true });
    await expect(deselectAll).toBeVisible();
    await deselectAll.click();
    await expect(page.getByLabel(/已选/)).toHaveCount(0);
    // R6: leading badges restore the 2-item selection for the flows below.
    await rows.nth(1).getByRole("checkbox").click();
    await rows.nth(3).getByRole("checkbox").click();
    await expect(page.getByLabel("已选 2 项")).toBeVisible();
    const bar = page.locator(".mp-selection-bar[data-open=\"true\"]");
    await expect(bar.getByRole("button", { name: "复制链接" })).toBeVisible();
    await expect(bar.getByRole("button", { name: "取消分享" })).toBeVisible();
    await expect(bar.getByRole("button", { name: "取消分享" })).toHaveClass(/mp-detail-action--danger/);
    // SHR-UI-F2: the revoke action reads as unlinking the share, not deleting the file.
    await expect(bar.getByRole("button", { name: "取消分享" }).locator('svg[data-icon="unlink"]')).toHaveCount(1);
    // SHR-UI-F1: every status word keeps its leading dot (never colour alone).
    await expect(table.locator(".mp-share-status[data-status]")).toHaveCount(5);
    for (const status of ["active", "expired", "revoked"]) {
      const cell = table.locator(`.mp-share-status[data-status="${status}"]`).first();
      await expect.poll(() => cell.evaluate((node) => {
        const dot = getComputedStyle(node, "::before");
        return dot.width === "6px" && dot.height === "6px" && dot.borderRadius === "50%" && dot.backgroundColor !== "rgba(0, 0, 0, 0)";
      }), status).toBe(true);
    }
    // Ctrl extends the selection.
    await rows.nth(5).click({ modifiers: ["Control"] });
    await expect(page.getByLabel("已选 3 项")).toBeVisible();
    await page.screenshot({ path: `dist/playwright/shr-ui/list-select-${size.tag}.png` });
    // R8: no load-more hint once all pages are in.
    await expect(page.getByText("正在加载更多…")).toHaveCount(0);
    // Batch revoke opens the confirmation listing every name.
    await bar.getByRole("button", { name: "取消分享" }).click();
    const confirm = page.getByRole("dialog", { name: "取消 3 个分享？" });
    await expect(confirm.getByRole("listitem")).toHaveCount(3);
    // CONS-R8: the dismiss button is 保留, never the action verb.
    await confirm.getByRole("button", { name: "保留" }).click();
    await expect(confirm).toHaveCount(0);
    // Clear through the summary capsule.
    await page.locator(".mp-selection-header").getByRole("button", { name: "取消选择" }).click();
    await expect(page.getByLabel(/已选/)).toHaveCount(0);
    await expect(page.locator(".mp-selection-bar[data-open=\"true\"]")).toHaveCount(0);
    // SHR-UI-F4: one row-actions button per active row, and every cell — including
    // the actions column — lies fully inside the card (no clipped ghost ellipsis).
    const frame = await table.evaluate((node) => {
      const wrap = node.closest<HTMLElement>(".mp-share-table-wrap")!;
      return {
        wrapRight: Math.round(wrap.getBoundingClientRect().right),
        overflow: wrap.scrollWidth - wrap.clientWidth,
        rows: [...wrap.querySelectorAll<HTMLElement>("tbody tr")].map((row) => ({
          active: row.querySelector(".mp-share-status")?.getAttribute("data-status") === "active",
          buttonRights: [...row.querySelectorAll<HTMLElement>(".mp-share-row-action")]
            .map((button) => Math.round(button.getBoundingClientRect().right)),
          clippedCells: [...row.children].filter((cell) => {
            const box = cell as HTMLElement;
            return box.scrollWidth > box.clientWidth + 1;
          }).length,
        })),
      };
    });
    expect(frame.overflow, `table overflow at ${size.width}`).toBeLessThanOrEqual(1);
    for (const row of frame.rows) {
      expect(row.buttonRights).toHaveLength(row.active ? 1 : 0);
      expect(row.clippedCells, "clipped cell renders a ghost ellipsis").toBe(0);
      for (const right of row.buttonRights) expect(right).toBeLessThanOrEqual(frame.wrapRight - 8);
    }
  }
});
