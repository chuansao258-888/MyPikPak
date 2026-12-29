import { expect, test, type Page } from "@playwright/test";
import { open } from "./fe01-geometry-helpers";

async function openDuplicateVideos(page: Page, width: number, height: number) {
  await open(page, width, height, "duplicates");
  await page.getByRole("button", { name: "使用 Google 登录" }).click({ timeout: 5_000 });
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible({ timeout: 5_000 });
  await page.getByRole("option", { name: /重复视频 A.mp4/ }).click({ timeout: 5_000 });
  await page.getByRole("option", { name: /重复视频 B.mp4/ }).click({ modifiers: ["Control"], timeout: 5_000 });
  await page.getByRole("button", { name: "查找重复" }).click({ timeout: 5_000 });
  await expect(page.getByRole("heading", { name: "重复文件" })).toBeVisible({ timeout: 5_000 });
}

async function rowLayout(page: Page) {
  return page.evaluate(() => {
    const intersects = (a: DOMRect, b: DOMRect) =>
      Math.min(a.right, b.right) - Math.max(a.left, b.left) > 0.5
      && Math.min(a.bottom, b.bottom) - Math.max(a.top, b.top) > 0.5;
    const textSelectors = ".mp-duplicate-status, .mp-duplicate-name, .mp-duplicate-badges, .mp-duplicate-path, .mp-duplicate-time";
    const rows = [...document.querySelectorAll<HTMLElement>(".mp-duplicate-row")];
    return {
      documentOverflow: document.documentElement.scrollWidth > document.documentElement.clientWidth + 1,
      scrollerOverflow: [...document.querySelectorAll<HTMLElement>(".mp-content-scroll")]
        .some((element) => element.scrollWidth > element.clientWidth + 1),
      rowOverflow: rows.some((row) => row.scrollWidth > row.clientWidth + 1),
      overlaps: rows.flatMap((row, rowIndex) => {
        const elements = [
          ...row.querySelectorAll<HTMLElement>(".mp-duplicate-check"),
          ...row.querySelectorAll<HTMLElement>(textSelectors),
        ].filter((element) => element.getBoundingClientRect().width > 0);
        const overlaps: string[] = [];
        for (let left = 0; left < elements.length; left += 1) {
          for (let right = left + 1; right < elements.length; right += 1) {
            const a = elements[left]!;
            const b = elements[right]!;
            if (intersects(a.getBoundingClientRect(), b.getBoundingClientRect())) {
              overlaps.push(`row ${rowIndex}: ${a.className} / ${b.className}`);
            }
          }
        }
        return overlaps;
      }),
    };
  });
}

for (const width of [1440, 980]) {
  test(`DUP-04..09 duplicate context and selection entry points, review, trash and undo (${width}px)`, async ({ page }) => {
    test.setTimeout(45_000);
    await open(page, width, 700, "duplicates");
    await page.getByRole("button", { name: "使用 Google 登录" }).click({ timeout: 5_000 });
    await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible({ timeout: 5_000 });
    await expect(page.getByRole("button", { name: "清理空间" })).toHaveCount(0);

    await page.getByRole("option", { name: /旅行照片/ }).click({ button: "right", timeout: 5_000 });
    await page.getByRole("menuitem", { name: "在此文件夹中查重" }).click({ timeout: 5_000 });
    await expect(page.getByRole("heading", { name: "重复文件" })).toBeVisible({ timeout: 5_000 });
    await expect(page.getByText("旅行原片.jpg", { exact: true })).toBeVisible({ timeout: 5_000 });
    await page.getByRole("button", { name: "返回" }).click({ timeout: 5_000 });

    const first = page.getByRole("option", { name: /重复视频 A.mp4/ });
    const second = page.getByRole("option", { name: /重复视频 B.mp4/ });
    await first.click({ timeout: 5_000 });
    await second.click({ modifiers: ["Control"], timeout: 5_000 });
    await expect(page.getByText("已选 2 项")).toBeVisible({ timeout: 5_000 });
    await page.getByRole("button", { name: "查找重复" }).click({ timeout: 5_000 });
    await expect(page.getByRole("heading", { name: "重复文件" })).toBeVisible({ timeout: 5_000 });
    await expect(page.getByRole("region", { name: "重复文件" }).getByText("重复视频 A.mp4", { exact: true })).toBeVisible({ timeout: 5_000 });
    await expect(page.getByRole("checkbox", { name: "移到回收站：重复视频 A.mp4" })).not.toBeChecked({ timeout: 5_000 });
    await expect(page.getByRole("checkbox", { name: "移到回收站：重复视频 B.mp4" })).toBeChecked({ timeout: 5_000 });
    await page.getByRole("button", { name: "移到回收站" }).click({ timeout: 5_000 });
    const dialog = page.getByRole("dialog");
    await expect(dialog.getByRole("heading", { name: /将 1 个重复文件移到回收站/ })).toBeVisible({ timeout: 5_000 });
    await dialog.getByRole("button", { name: "移到回收站" }).click({ timeout: 5_000 });
    await expect(page.getByText(/已移到回收站 1 个/)).toBeVisible({ timeout: 5_000 });
    await page.getByRole("button", { name: "撤销" }).click({ timeout: 5_000 });
    await expect(page.getByText(/共 1 组 · 可释放/)).toBeVisible({ timeout: 5_000 });
  });
}

test.describe("DUP-10 every copy can be chosen for the trash", () => {
  for (const [width, height] of [[1440, 900], [980, 720]] as const) {
    test(`${width}x${height}`, async ({ page }, testInfo) => {
      await openDuplicateVideos(page, width, height);
      const first = page.getByRole("checkbox", { name: "移到回收站：重复视频 A.mp4", exact: true });
      const second = page.getByRole("checkbox", { name: "移到回收站：重复视频 B.mp4", exact: true });
      const firstRow = page.locator(".mp-duplicate-row").filter({ hasText: "重复视频 A.mp4" });
      const secondRow = page.locator(".mp-duplicate-row").filter({ hasText: "重复视频 B.mp4" });

      await expect(first).not.toBeChecked();
      await expect(second).toBeChecked();
      await expect(firstRow.locator(".mp-duplicate-status")).toHaveText("保留");
      await expect(secondRow.locator(".mp-duplicate-status")).toHaveText("移到回收站");

      await first.check();
      await expect(first).toBeChecked();
      await expect(second).toBeChecked();
      await expect(firstRow.locator(".mp-duplicate-status")).toHaveText("移到回收站");
      await expect(secondRow.locator(".mp-duplicate-status")).toHaveText("移到回收站");
      await expect(firstRow.locator(".mp-duplicate-name")).toHaveCSS("text-decoration-line", "line-through");
      await expect(firstRow.getByRole("button", { name: "移到回收站" })).toHaveCount(0);
      await expect(page.locator(".mp-duplicate-card-head").getByText("这组一份都不留", { exact: true })).toBeVisible();

      const bar = page.locator(".mp-selection-bar[data-open='true']:not([aria-hidden='true'])");
      await expect(bar).toContainText("已标记 2 个");
      await expect.poll(() => rowLayout(page)).toEqual({
        documentOverflow: false,
        scrollerOverflow: false,
        rowOverflow: false,
        overlaps: [],
      });
      await page.screenshot({
        path: testInfo.outputPath(`dup-10-${width}x${height}-group.png`),
        animations: "disabled",
      });

      await bar.getByRole("button", { name: "移到回收站" }).click({ timeout: 5_000 });
      const dialog = page.getByRole("dialog");
      await expect(dialog.getByRole("heading", { name: "将 2 个重复文件移到回收站？", exact: true })).toBeVisible();
      await expect(dialog.getByText("其中 1 组一份都不留。", { exact: true })).toBeVisible();
      await page.screenshot({
        path: testInfo.outputPath(`dup-10-${width}x${height}-dialog.png`),
        animations: "disabled",
      });
    });
  }
});

test.describe("LC-123 stopping a duplicate search", () => {
  for (const [width, height] of [[1440, 900], [980, 720]] as const) {
    test(`${width}x${height}`, async ({ page }, testInfo) => {
      await page.setViewportSize({ width, height });
      await page.goto("/?scenario=duplicates&duplicatesDelayMs=60000&chrome=hidden");
      await page.getByRole("button", { name: "使用 Google 登录" }).click({ timeout: 5_000 });
      await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible({ timeout: 5_000 });
      await page.getByRole("option", { name: /重复视频 A.mp4/ }).click({ timeout: 5_000 });
      await page.getByRole("option", { name: /重复视频 B.mp4/ }).click({ modifiers: ["Control"], timeout: 5_000 });
      await page.getByRole("button", { name: "查找重复" }).click({ timeout: 5_000 });

      await expect(page.getByRole("heading", { name: "重复文件" })).toBeVisible({ timeout: 5_000 });
      await expect(page.getByText("正在查找重复文件…", { exact: true })).toBeVisible({ timeout: 5_000 });
      await expect(page.getByRole("button", { name: "停止", exact: true })).toBeVisible({ timeout: 5_000 });
      await page.screenshot({
        path: testInfo.outputPath(`lc123-${width}x${height}-searching.png`),
        animations: "disabled",
      });

      await page.getByRole("button", { name: "停止", exact: true }).click({ timeout: 5_000 });
      await expect(page.getByText("已停止查找", { exact: true })).toBeVisible({ timeout: 5_000 });
      await expect(page.getByRole("button", { name: "重新查找", exact: true })).toBeVisible({ timeout: 5_000 });
      await expect(page.getByText("查找重复文件失败")).toHaveCount(0);
      await page.screenshot({
        path: testInfo.outputPath(`lc123-${width}x${height}-stopped.png`),
        animations: "disabled",
      });

      await page.getByRole("button", { name: "重新查找", exact: true }).click({ timeout: 5_000 });
      await expect(page.getByText(/共 1 组 · 可释放/)).toBeVisible({ timeout: 5_000 });
      await expect(page.getByRole("region", { name: "重复文件" }).getByText("重复视频 A.mp4", { exact: true })).toBeVisible({ timeout: 5_000 });
    });
  }
});
