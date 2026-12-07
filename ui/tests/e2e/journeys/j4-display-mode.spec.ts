import { expect, test } from "@playwright/test";

const VIEWPORTS = [
  { width: 1440, height: 900 },
  { width: 980, height: 700 },
] as const;

async function openSortMenu(page: import("@playwright/test").Page) {
  const trigger = page.locator(".mp-sort-trigger:visible");
  if (await trigger.isVisible()) {
    await trigger.click();
    return;
  }
  // UXC-A: compact keeps sort as a one-click icon on the title row.
  await page.getByRole("button", { name: "排序", exact: true }).click();
}

async function expectSortSelected(page: import("@playwright/test").Page, label: string) {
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

for (const vp of VIEWPORTS) {
  test(`DSP-B01..B05: per-folder sort/view persists across reload, global flag applies to B, search never mutates folder modes (${vp.width}x${vp.height})`, async ({ page }) => {
    await page.setViewportSize(vp);
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/?scenario=m7b&persistDisplayModes=1&chrome=hidden&delayMs=0");
    await page.evaluate(() => window.sessionStorage.clear());
    await page.reload();

    await page.getByRole("button", { name: "使用 Google 登录" }).click();
    await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();

    // Folder B (root) starts at default: 修改时间（最新优先）, grid.
    await expectSortSelected(page, "修改时间（最新优先）");
    await expect(page.getByRole("button", { name: "网格视图" })).toHaveAttribute("aria-pressed", "true");

    // Enter folder A (旅行照片), set sort = 名称（升序） and view = 列表视图.
    await page.getByRole("option", { name: /旅行照片/ }).dblclick();
    await expect(page.getByRole("heading", { name: "旅行照片", exact: true })).toBeVisible();

    await openSortMenu(page);
    await page.getByRole("menuitemradio", { name: "名称（升序）" }).click();
    await expectSortSelected(page, "名称（升序）");

    await page.getByRole("button", { name: "列表视图" }).click();
    await expect(page.getByRole("button", { name: "列表视图" })).toHaveAttribute("aria-pressed", "true");
    await page.waitForTimeout(450);

    // Folder B stays default.
    await page.getByRole("navigation", { name: "目录路径" }).getByRole("button", { name: "全部文件" }).click();
    await expectSortSelected(page, "修改时间（最新优先）");
    await expect(page.getByRole("button", { name: "网格视图" })).toHaveAttribute("aria-pressed", "true");

    // Reload keeps A's sort and view.
    await page.reload();
    await page.getByRole("button", { name: "使用 Google 登录" }).click();
    await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
    await page.getByRole("option", { name: /旅行照片/ }).dblclick();
    await expectSortSelected(page, "名称（升序）");
    await expect(page.getByRole("button", { name: "列表视图" })).toHaveAttribute("aria-pressed", "true");

    // DSP-B05: Search never changes folder modes.
    const searchField = page.getByRole("textbox", { name: "搜索云盘文件、文件夹" });
    await searchField.fill("海边");
    await page.keyboard.press("Enter");
    await expect(page.getByRole("heading", { name: "“海边” 的搜索结果" })).toBeVisible();
    await page.getByRole("navigation", { name: "主导航" }).getByRole("button", { name: "全部文件" }).click();
    await expectSortSelected(page, "名称（升序）");

    // DSP-B02: enabling 全部文件夹使用相同的排序 in 设置 applies A's new sort to B (root).
    const settingsBtn = page.getByRole("button", { name: "设置" });
    if (!(await settingsBtn.isVisible())) {
      await page.setViewportSize({ width: 1440, height: 900 });
      await settingsBtn.click();
      await page.setViewportSize(vp);
    } else {
      await settingsBtn.click();
    }
    const settingsDialog = page.getByRole("dialog", { name: "设置" });
    await settingsDialog.getByRole("radio", { name: "全部文件夹使用相同的排序" }).click();
    await settingsDialog.getByRole("button", { name: "关闭" }).click();

    await openSortMenu(page);
    await page.getByRole("menuitemradio", { name: "名称（升序）" }).click();
    await page.waitForTimeout(450);

    await page.getByRole("navigation", { name: "目录路径" }).getByRole("button", { name: "全部文件" }).click();
    await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
    await expectSortSelected(page, "名称（升序）");
  });
}
