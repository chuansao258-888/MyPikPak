// CONS lane dng — destructive confirm button style (DESIGN.md CONS-R13): every T4
// destructive confirm button is a danger-tint secondary (never solid red, never
// colourless); the dismiss button is a plain secondary. Reference: CollectionTrashDialog.
// Reaching the shared unit coverage in tests/unit/cons-dng.test.tsx, this spec proves the
// same contract on the visible dialogs at 1440x900 and 980x720.
import { expect, test, type Locator, type Page } from "@playwright/test";

const VIEWPORTS: [number, number][] = [[1440, 900], [980, 720]];

async function assertDangerTintSecondary(confirm: Locator) {
  await expect(confirm).toBeVisible();
  await expect(confirm).toHaveClass(/mp-btn--danger-tint/);
  await expect(confirm).toHaveClass(/mp-btn--secondary/);
  await expect(confirm).not.toHaveClass(/mp-btn-danger-solid/);
}

async function signIn(page: Page, w: number, h: number, scenario: string) {
  await page.setViewportSize({ width: w, height: h });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto(`/?scenario=${scenario}&chrome=hidden&delayMs=0`);
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
}

const navTo = (page: Page, name: string) =>
  page.getByRole("navigation", { name: "主导航" }).getByRole("button", { name, exact: true });

for (const [w, h] of VIEWPORTS) {
  test.describe(`cons-dng @ ${w}x${h}`, () => {
    test("CONS-R13 trash 清空回收站 confirm is danger-tint secondary", async ({ page }) => {
      await signIn(page, w, h, "m4-writes");
      await navTo(page, "回收站").click();
      await expect(page.getByRole("button", { name: "清空回收站", exact: true })).toBeVisible();
      await page.getByRole("button", { name: "清空回收站", exact: true }).click();
      const dialog = page.getByRole("dialog", { name: "清空回收站" });
      await expect(dialog).toBeVisible();
      await assertDangerTintSecondary(dialog.getByRole("button", { name: "清空回收站", exact: true }));
      // dismiss is a plain secondary, no danger tint
      const dismiss = dialog.getByRole("button", { name: "取消" });
      await expect(dismiss).toHaveClass(/mp-btn--secondary/);
      await expect(dismiss).not.toHaveClass(/mp-btn--danger-tint/);
    });

    test("CONS-R13 transfer delete confirm is danger-tint secondary", async ({ page }) => {
      await signIn(page, w, h, "ui-active-transfers");
      await page.getByRole("navigation").getByRole("button", { name: /传输/ }).click();
      await expect(page.getByRole("heading", { name: "传输", exact: true })).toBeVisible();
      await page.getByRole("button", { name: "全选" }).click();
      await page.locator('.mp-shell > .mp-selection-bar[data-open="true"]').getByRole("button", { name: "删除" }).click();
      const dialog = page.getByRole("dialog");
      await expect(dialog).toBeVisible();
      await assertDangerTintSecondary(dialog.locator(".mp-dialog-footer button").last());
    });

    test("CONS-R13 history clear-all confirm is danger-tint secondary", async ({ page }) => {
      await signIn(page, w, h, "history-list");
      await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
      await navTo(page, "播放历史").click();
      await expect(page.getByRole("heading", { name: "播放历史", exact: true })).toBeVisible();
      await page.locator(".mp-content-title-row").getByRole("button", { name: "清除播放历史" }).click();
      const dialog = page.getByRole("dialog", { name: "清除播放历史？" });
      await expect(dialog).toBeVisible();
      await assertDangerTintSecondary(dialog.getByRole("button", { name: "确认清除" }));
    });
  });
}
