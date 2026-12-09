import { expect, test, type Page } from "@playwright/test";
import { expectDialogCentred } from "./helpers/dialog";

const VIEWPORTS = [
  { width: 1440, height: 900 },
  { width: 980, height: 700 },
] as const;

const SHOTS_DIR = "C:/Users/guany/Desktop/MyPikPak/.local/executor-logs/dsp-b05-shots";

async function openSortMenu(page: Page) {
  const trigger = page.locator(".mp-sort-trigger:visible");
  if (await trigger.isVisible()) {
    await trigger.click();
    return;
  }
  // UXC-A: compact keeps sort as a one-click icon on the title row.
  await page.getByRole("button", { name: "排序", exact: true }).click();
}

async function expectSortSelected(page: Page, label: string) {
  const trigger = page.locator(".mp-sort-trigger:visible");
  if (await trigger.isVisible()) {
    await expect(trigger).toContainText(label);
    return;
  }
  await openSortMenu(page);
  await expect(page.getByRole("menuitemradio", { name: label })).toHaveAttribute("aria-checked", "true");
  await page.keyboard.press("Escape");
  await expect(page.getByRole("menu")).toHaveCount(0);
}

async function openSettings(page: Page, vp: { width: number; height: number }) {
  const settingsBtn = page.getByRole("button", { name: "设置" });
  if (!(await settingsBtn.isVisible())) {
    await page.setViewportSize({ width: 1440, height: 900 });
    await settingsBtn.click();
    await page.setViewportSize(vp);
    return;
  }
  await settingsBtn.click();
}

for (const vp of VIEWPORTS) {
  test(`DSP-B05: global display flags live in Settings, not toolbar/sort menu (${vp.width}x${vp.height})`, async ({ page }) => {
    await page.setViewportSize(vp);
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/?scenario=m7b&persistDisplayModes=1&chrome=hidden&delayMs=0");
    await page.evaluate(() => window.sessionStorage.clear());
    await page.reload();

    await page.getByRole("button", { name: "使用 Google 登录" }).click();
    await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();

    // 1. Files header no longer has a switch named 应用到所有文件夹.
    await expect(page.getByRole("switch", { name: "应用到所有文件夹" })).toHaveCount(0);
    // UXC-B: the root header has no path row, so capture the visible title row.
    await page.locator(".mp-content-title-row:visible").screenshot({
      path: `${SHOTS_DIR}/files-header-${vp.width}.png`,
    });

    // 2. Sort menu no longer has 应用到所有文件夹.
    await openSortMenu(page);
    await expect(page.getByRole("menuitemcheckbox", { name: "应用到所有文件夹" })).toHaveCount(0);
    await page.keyboard.press("Escape");
    await expect(page.getByRole("menu")).toHaveCount(0);

    // 3. Open 设置 and verify both radio groups + default options.
    await openSettings(page, vp);
    const dialog = page.getByRole("dialog", { name: "设置" });
    await expect(dialog).toBeVisible();
    await expectDialogCentred(page, dialog);

    const orderGlobal = dialog.getByRole("radio", { name: "全部文件夹使用相同的排序" });
    const viewGlobal = dialog.getByRole("radio", { name: "全部文件夹使用相同的视图模式" });
    await expect(dialog.getByRole("radio", { name: "调整排序方式仅针对当前文件夹生效" })).toBeChecked();
    await expect(dialog.getByRole("radio", { name: "调整视图仅针对当前文件夹生效" })).toBeChecked();

    await dialog.locator(".mp-settings-scroll").evaluate((el) => {
      el.scrollTop = el.scrollHeight;
    });
    await dialog.screenshot({
      path: `${SHOTS_DIR}/settings-basic-${vp.width}.png`,
    });

    // 4. Choose 全部文件夹使用相同的排序 and 全部文件夹使用相同的视图模式.
    await orderGlobal.click();
    await viewGlobal.click();
    await expect(orderGlobal).toBeChecked();
    await expect(viewGlobal).toBeChecked();
    await dialog.getByRole("button", { name: "关闭" }).click();
    await expect(dialog).toHaveCount(0);

    // 5. Enter folder A (旅行照片), change sort and view -> both apply in folder B (root).
    await page.getByRole("option", { name: /旅行照片/ }).dblclick();
    await expect(page.getByRole("heading", { name: "旅行照片", exact: true })).toBeVisible();

    await openSortMenu(page);
    await page.getByRole("menuitemradio", { name: "名称（升序）" }).click();
    await expectSortSelected(page, "名称（升序）");

    await page.getByRole("button", { name: "列表视图" }).click();
    await expect(page.getByRole("button", { name: "列表视图" })).toHaveAttribute("aria-pressed", "true");
    await page.waitForTimeout(450);

    // Navigate back to folder B (root) -> inherits both sort and view from global.
    await page.getByRole("navigation", { name: "目录路径" }).getByRole("button", { name: "全部文件" }).click();
    await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
    await expectSortSelected(page, "名称（升序）");
    await expect(page.getByRole("button", { name: "列表视图" })).toHaveAttribute("aria-pressed", "true");
  });
}
