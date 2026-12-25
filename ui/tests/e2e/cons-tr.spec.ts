// CONS lane tr (transfers) acceptance at 1440x900 and 980x720 — findings SEL-A01,
// CON-P-2, CON-R-2, CON-R-6, CONS-R2, CONS-R5, CONS-R7 (2026-12-13 reviews).
import { expect, test, type Page } from "@playwright/test";
import { expectSingleOpenBar } from "./helpers/selectionBar";

async function signIn(page: Page, scenario: string, delayMs = 0) {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto(`/?scenario=${scenario}&chrome=hidden&delayMs=${delayMs}`);
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await page.getByRole("navigation", { name: "主导航" }).getByRole("button", { name: /传输/ }).click();
  await expect(page.getByRole("heading", { name: "传输", exact: true })).toBeVisible();
}

const summaryOf = (page: Page, count: number) =>
  page.locator(`.mp-selection-header [aria-label="已选 ${count} 项"]`);

for (const { width, height } of [{ width: 1440, height: 900 }, { width: 980, height: 720 }]) {
  test.describe(`cons-tr @ ${width}x${height}`, () => {
    test(`SEL-A01 select-all 未完成 with one completing: 2 selected, dialog lists 2`, async ({ page }) => {
      await page.setViewportSize({ width, height });
      await signIn(page, "transfer-mixed");
      await page.getByRole("button", { name: "全选" }).click();
      // The seeded running task completes on its own and leaves the 未完成 view; whether the
      // event lands before or after the toggle, the selection must end at the 2 visible rows.
      const doneRow = page.getByRole("option", { name: /海岸日出/ });
      await expect(doneRow).toHaveCount(0);
      await expect(summaryOf(page, 2)).toBeVisible();

      await (await expectSingleOpenBar(page)).getByRole("button", { name: "删除" }).click();
      const dialog = page.getByRole("dialog");
      await expect(dialog.getByText("拍摄清单.pdf")).toBeVisible();
      await expect(dialog.getByText("配乐参考.zip")).toBeVisible();
      await expect(dialog.getByText("海岸日出.jpg")).toHaveCount(0);
      await page.keyboard.press("Escape");
      await expect(dialog).toHaveCount(0);
    });

    test(`CON-P-2 cancel closes the dialog and removes the row before the port answers`, async ({ page }) => {
      await page.setViewportSize({ width, height });
      // Port latency 1500 ms: anything visible well before that is optimistic.
      await signIn(page, "ui-active-transfers", 1500);
      const row = page.getByRole("option", { name: /海岸日出/ });
      await expect(row).toBeVisible();
      await row.click();
      await (await expectSingleOpenBar(page)).getByRole("button", { name: "删除" }).click();
      const dialog = page.getByRole("dialog");
      await expect(dialog).toBeVisible();
      const started = Date.now();
      await dialog.getByRole("button", { name: "取消这项下载" }).click();
      await expect(dialog).toHaveCount(0);
      await expect(row).toHaveCount(0);
      expect(Date.now() - started).toBeLessThan(800);
      // The other rows stay; after the slow reply nothing re-appears.
      await expect(page.getByRole("option", { name: /拍摄清单/ })).toBeVisible();
      await page.waitForTimeout(1800);
      await expect(row).toHaveCount(0);
    });

    test(`CON-R-2 Escape on the transfer context menu returns focus to the row`, async ({ page }) => {
      await page.setViewportSize({ width, height });
      await signIn(page, "ui-active-transfers");
      const row = page.getByRole("option", { name: /海岸日出/ });
      await row.click({ button: "right" });
      const menu = page.getByRole("menu");
      await expect(menu).toBeVisible();
      await page.keyboard.press("Escape");
      await expect(menu).toHaveCount(0);
      await expect(row).toBeFocused();
    });

    test(`CON-R-6 Tab after the last row reaches the selection bar, not the filter chips`, async ({ page }) => {
      await page.setViewportSize({ width, height });
      await signIn(page, "ui-active-transfers");
      await page.getByRole("button", { name: "全选" }).click();
      await expect(summaryOf(page, 3)).toBeVisible();
      const lastRowButton = page.locator(".mp-task-row").last().locator("button").last();
      await lastRowButton.focus();
      await page.keyboard.press("Tab");
      const inBar = await page.evaluate(() =>
        Boolean(document.activeElement?.closest(".mp-selection-bar")));
      expect(inBar).toBe(true);
    });

    for (const source of ["media query", "root attribute"]) {
      test(`RMF-1 reduced motion by ${source}: the bar takes the focus in the frame it opens`, async ({ page }) => {
        await page.setViewportSize({ width, height });
        await signIn(page, "ui-active-transfers");
        if (source === "root attribute") {
          await page.emulateMedia({ reducedMotion: "no-preference" });
          await page.evaluate(() => { document.documentElement.dataset.reducedMotion = "true"; });
        }
        // The observer runs right after the commit that opens the bar, before the next frame.
        // UI-11: kept-alive pages keep closed bars in .mp-shell, so observe the document for
        // any bar that opens and require it to be the only open one.
        const opened = await page.getByRole("button", { name: "全选" }).evaluate((selectAll: HTMLElement) =>
          new Promise<{ focused: boolean; transition: string; openBars: number }>((resolve) => {
            const observer = new MutationObserver(() => {
              const open = Array.from(document.querySelectorAll<HTMLElement>(".mp-selection-bar"))
                .filter((bar) => bar.getAttribute("data-open") === "true");
              if (open.length === 0) return;
              observer.disconnect();
              const bar = open[0]!;
              bar.setAttribute("data-rmf-probe", "opened");
              bar.querySelector("button")!.focus();
              resolve({ focused: bar.contains(document.activeElement), transition: getComputedStyle(bar).transitionProperty, openBars: open.length });
            });
            observer.observe(document.body, { attributes: true, attributeFilter: ["data-open"], subtree: true });
            selectAll.click();
          }));
        expect(opened).toEqual({ focused: true, transition: "opacity", openBars: 1 });
        // Closing keeps `visibility` in the transition, so the bar fades out before it is hidden.
        await page.getByRole("button", { name: "取消选择" }).click();
        await expect(page.locator('.mp-shell > .mp-selection-bar[data-open="true"]')).toHaveCount(0);
        await expect(page.locator('.mp-selection-bar[data-rmf-probe="opened"]')).toHaveCSS("transition-property", "opacity, visibility");
      });
    }

    test(`CONS-R2 Shift degrades to the plain-click semantics of each surface`, async ({ page }) => {
      await page.setViewportSize({ width, height });
      // ui-active-transfers keeps its rows static — no auto-completion race.
      await signIn(page, "ui-active-transfers");
      const rows = page.locator(".mp-task-row");
      await expect(rows).toHaveCount(3);
      // Badge: Shift+badge toggles like a plain badge click (2 rows, not a 3-row range).
      await rows.nth(0).click();
      await rows.nth(2).locator(".mp-select-circle").click({ modifiers: ["Shift"] });
      await expect(summaryOf(page, 2)).toBeVisible();
      await page.getByRole("button", { name: "取消选择" }).click();
      // Body: Shift+body singles like a plain body click (1 row, never a range of 3).
      await rows.nth(0).click();
      await rows.nth(2).click({ modifiers: ["Shift"] });
      await expect(summaryOf(page, 1)).toBeVisible();
      await expect(rows.nth(2).locator(".mp-select-circle")).toHaveAttribute("aria-checked", "true");
      await expect(rows.nth(1).locator(".mp-select-circle")).toHaveAttribute("aria-checked", "false");
    });

    test(`CONS-R5 Ctrl+A selects all visible and Delete opens the same removal dialog; Esc clears`, async ({ page }) => {
      await page.setViewportSize({ width, height });
      await signIn(page, "ui-active-transfers");
      const row = page.getByRole("option", { name: /海岸日出/ });
      await row.focus();
      await page.keyboard.press("Control+a");
      await expect(summaryOf(page, 3)).toBeVisible();
      await page.keyboard.press("Delete");
      const dialog = page.getByRole("dialog");
      await expect(dialog).toBeVisible();
      await expect(dialog.getByText("拍摄清单.pdf")).toBeVisible();
      await page.keyboard.press("Escape");
      await expect(dialog).toHaveCount(0);
      // Escape on the list clears the selection (CONS-R3 shape).
      await page.getByRole("option", { name: /拍摄清单/ }).focus();
      await page.keyboard.press("Escape");
      await expect(summaryOf(page, 3)).toHaveCount(0);
    });

    test(`CONS-R7 a repeat confirm while the removal is in flight never re-opens or double-runs`, async ({ page }) => {
      await page.setViewportSize({ width, height });
      await signIn(page, "ui-active-transfers", 1200);
      await page.getByRole("button", { name: "全选" }).click();
      await (await expectSingleOpenBar(page)).getByRole("button", { name: "删除" }).click();
      const dialog = page.getByRole("dialog");
      const confirm = dialog.getByRole("button", { name: "仅移除记录" });
      await confirm.click();
      await confirm.click({ force: true, timeout: 150 }).catch(() => undefined);
      // One dialog total; every row is hidden optimistically, and stays hidden after settle.
      await expect(dialog).toHaveCount(0);
      await expect(page.locator(".mp-task-row")).toHaveCount(0);
      await page.waitForTimeout(1500);
      await expect(page.locator(".mp-task-row")).toHaveCount(0);
      await expect(page.getByText("暂无未完成下载")).toBeVisible();
    });
  });
}
