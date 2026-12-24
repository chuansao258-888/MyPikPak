import fs from "node:fs";
import path from "node:path";
import { expect, test, type Page } from "@playwright/test";

// FB-22 / W2A-R1 (2026-12-19): the picker search field filters folders from the
// local index (m7b carries the preview search port), shows the matching folder
// with its parent path, selects it, and renders the empty state for a miss.

const SHOT_DIR = path.resolve(import.meta.dirname, "../../../.shots/wave-a");
const LC_SHOTS = path.resolve(import.meta.dirname, "../../dist/playwright/lc15");

async function openMovePicker(page: Page, source = /海边日记\.mp4/) {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("/?scenario=m7b&chrome=hidden&delayMs=0");
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("option").first()).toBeVisible();
  await page.getByRole("option", { name: source }).click({ button: "right" });
  await page.getByRole("menuitem", { name: "移动到", exact: true }).click();
  const picker = page.getByRole("dialog", { name: "移动到" });
  await expect(picker).toBeVisible();
  return picker;
}

for (const viewport of [
  { width: 1440, height: 900 },
  { width: 980, height: 720 },
]) {
  test(`picker search filters local folders and selects a result at ${viewport.width}x${viewport.height}`, async ({ page }) => {
    await page.setViewportSize(viewport);
    const picker = await openMovePicker(page);
    const input = picker.getByRole("textbox", { name: "搜索文件夹" });

    // Root list first.
    await expect(picker.getByRole("option", { name: "2026 夏季归档" })).toBeVisible();

    // Matching keyword: only the matching folder, with its full parent path.
    await input.fill("旅行");
    await expect(picker.getByRole("option", { name: "旅行照片", exact: true })).toBeVisible();
    await expect(picker.getByRole("option")).toHaveCount(1);
    await expect(picker.getByRole("option", { name: "2026 夏季归档" })).toHaveCount(0);
    await expect(picker.getByRole("option", { name: "全部文件" })).toHaveCount(0);
    await expect(picker.locator(".mp-picker-row")).toHaveAttribute("title", "全部文件 / 旅行照片");

    // Non-matching keyword: empty state replaces the list.
    await input.fill("不存在的文件夹");
    await expect(picker.getByText("未找到匹配的文件夹")).toBeVisible();
    await expect(picker.getByRole("option")).toHaveCount(0);

    // Back to the matching results for the screenshot (captured after results render).
    await input.fill("旅行");
    await expect(picker.getByRole("option", { name: "旅行照片", exact: true })).toBeVisible();
    fs.mkdirSync(SHOT_DIR, { recursive: true });
    await page.screenshot({
      path: path.join(SHOT_DIR, `picker-search-${viewport.width}.png`),
      animations: "disabled",
    });

    // Choosing the result selects it and advances to the target confirmation.
    await picker.getByRole("option", { name: "旅行照片", exact: true }).click();
    await expect(picker.getByRole("option", { name: "旅行照片", exact: true })).toHaveAttribute("aria-selected", "true");
    const confirm = picker.getByRole("button", { name: "移动到此处" });
    await expect(confirm).toBeEnabled();
    await confirm.click();
    await expect(page.getByRole("textbox", { name: "搜索文件夹" })).toHaveCount(0);
  });

  test(`LC-6 a search hit below the moved folder is blocked, its namesake elsewhere is not, at ${viewport.width}x${viewport.height}`, async ({ page }) => {
    await page.setViewportSize(viewport);
    const picker = await openMovePicker(page, /旅行照片/);
    await picker.getByRole("textbox", { name: "搜索文件夹" }).fill("海岸与灯塔");
    // Two folders share the name: one lies inside the moved folder, one does not.
    const below = picker.getByTitle("全部文件 / 旅行照片 / 海岸与灯塔").getByRole("option");
    const elsewhere = picker.getByTitle("全部文件 / 2026 夏季归档 / 海岸与灯塔").getByRole("option");
    await expect(below).toHaveAttribute("aria-disabled", "true");
    await expect(elsewhere).toHaveAttribute("aria-disabled", "false");
    await below.click({ force: true });
    await expect(below).toHaveAttribute("aria-selected", "false");
    await page.screenshot({ path: path.join(LC_SHOTS, `picker-blocked-${viewport.width}.png`), animations: "disabled" });
    await elsewhere.click();
    await expect(elsewhere).toHaveAttribute("aria-selected", "true");
    await expect(picker.getByRole("button", { name: "移动到此处" })).toBeEnabled();
  });
}
