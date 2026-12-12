import { expect, test, type Page } from "@playwright/test";

// CONS lane se: search page cross-page consistency (SEL-A04, SEL-A05, CON-P-7, CONS-R5/CON-A-4).

async function signIn(page: Page, viewport: { width: number; height: number }, searchState?: string, scenario = "m7a") {
  await page.setViewportSize(viewport);
  await page.emulateMedia({ reducedMotion: "reduce" });
  const state = searchState ? `&searchState=${searchState}` : "";
  await page.goto(`/?scenario=${scenario}&chrome=hidden&delayMs=0${state}`);
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
}

const field = (page: Page) => page.getByRole("textbox", { name: "搜索云盘文件、文件夹" });

async function searchResults(page: Page, keyword = "海") {
  await field(page).fill(keyword);
  await page.keyboard.press("Enter");
  await expect(page.getByRole("heading", { name: `“${keyword}” 的搜索结果` })).toBeVisible();
}

for (const viewport of [{ width: 1440, height: 900 }, { width: 980, height: 720 }]) {
  test.describe(`CONS lane se @ ${viewport.width}x${viewport.height}`, () => {
    // SEL-A05 (CONS-R9): the sort control compacts on narrow windows with the FilesPage
    // 1120 px rule instead of staying a full text button.
    test("SEL-A05 sort control matches the FilesPage compact rule", async ({ page }) => {
      await signIn(page, viewport);
      await searchResults(page);
      // The sort control lives in the page header (portaled), so scope by visibility.
      const icon = page.locator(".mp-sort-icon:visible");
      const trigger = page.locator(".mp-sort-trigger:visible");
      const isNarrow = viewport.width <= 1120;
      if (isNarrow) {
        await expect(icon).toHaveCount(1);
        await expect(trigger).toHaveCount(0);
        const box = await icon.boundingBox();
        expect(box?.width).toBeLessThanOrEqual(34);
      } else {
        await expect(trigger).toHaveCount(1);
        await expect(icon).toHaveCount(0);
        const box = await trigger.boundingBox();
        expect(box?.width).toBeGreaterThanOrEqual(36);
      }
    });

    // CON-P-7 (CONS-R10): an index failure replaces 「没有匹配结果」 with one failure state + 重试.
    test("CON-P-7 index failure never shows 没有匹配结果 and retries", async ({ page }) => {
      await signIn(page, viewport, "failed");
      await searchResults(page);
      await expect(page.getByText(/索引建立失败：/)).toBeVisible();
      await expect(page.getByText("没有匹配结果")).toHaveCount(0);
      const retry = page.getByRole("button", { name: "重试" });
      await expect(retry).toHaveCount(1);
      await retry.click();
      await expect(page.getByText(/索引建立中/)).toBeVisible();
    });

    // CONS-R5 / CON-A-4: Ctrl+A, Delete and F2 work on the search list through one contract.
    test("CONS-R5 Ctrl+A mirrors 全选, Delete moves to trash with undo, F2 renames", async ({ page }) => {
      // m7b: the preview scenario that carries both the search port and the trash port.
      await signIn(page, viewport, undefined, "m7b");
      await searchResults(page);
      const list = page.locator(".mp-search-results [role='listbox']");
      const rows = page.locator(".mp-search-results [role='option']");
      await expect(rows.first()).toBeVisible();

      // Ctrl+A selects every loaded hit — the same set the 全选 button uses (CONS-R1).
      await rows.first().click();
      await list.press("Control+a");
      await expect.poll(async () => {
        const total = await rows.count();
        const selected = await page.locator(".mp-search-results [role='option'][aria-selected='true']").count();
        return selected > 1 && selected === total ? selected : 0;
      }).toBeGreaterThan(1);
      await expect(page.getByRole("button", { name: "取消全选", exact: true })).toBeVisible();
      await page.getByRole("button", { name: "取消全选", exact: true }).click();
      await expect(page.getByRole("button", { name: "全选", exact: true })).toBeVisible();

      // F2 opens the rename dialog for a single selection.
      const victim = rows.filter({ hasText: "海边日记" }).first();
      await victim.click();
      await expect(victim).toHaveAttribute("aria-selected", "true");
      await victim.press("F2");
      await expect(page.getByRole("dialog").getByText("新名称")).toBeVisible();
      await page.getByRole("dialog").getByRole("button", { name: "取消", exact: true }).click();
      await expect(page.getByRole("dialog")).toHaveCount(0);

      // Delete runs the bottom-bar 移到回收站 (immediate + 撤销, CONS-R6/OQ-03).
      await victim.press("Delete");
      await expect(rows.filter({ hasText: "海边日记" })).toHaveCount(0);
      const undo = page.getByRole("button", { name: "撤销", exact: true });
      await expect(undo.first()).toBeVisible();
      await undo.first().click();
      // The search list keeps its page (no live restore downlink); a re-query proves the
      // 撤销 actually moved the entry back.
      await field(page).fill("海边日记");
      await page.keyboard.press("Enter");
      await expect(rows.filter({ hasText: "海边日记" }).first()).toBeVisible();
    });

    // SEL-A04 (CONS-R11): pin parity with FilesPage; App.tsx passes localPins to <SearchShell>.
    test("SEL-A04 search hits gain 固定/取消固定 like FilesPage", async ({ page }) => {
      await signIn(page, viewport);
      await searchResults(page);
      // keep-alive pages may hold a hidden row with the same name; target the visible search hit.
      const row = page.locator(".mp-search-results [role='option']:visible", { hasText: "海边日记" }).first();
      await row.click({ button: "right" });
      await expect(page.getByRole("menuitem", { name: "固定" })).toBeVisible();
      await page.getByRole("menuitem", { name: "固定" }).click();
      await row.click({ button: "right" });
      await expect(page.getByRole("menuitem", { name: "取消固定" })).toBeVisible();
      await page.keyboard.press("Escape");
      // The 已固定 page sees the same pin.
      await page.getByRole("button", { name: "取消固定" }).click();
    });
  });
}
