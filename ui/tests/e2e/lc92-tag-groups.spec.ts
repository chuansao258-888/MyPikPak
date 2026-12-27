import { expect, test, type Page } from "@playwright/test";
import { importDemoWorks, openNav, shoot, signInAt } from "./helpers/lc15-pages";

const HEADINGS = ["主题", "角色", "服装", "体型", "玩法", "类别", "媒体", "其他"];
const COUNTS = ["7", "3", "1", "1", "1", "2", "3", "2"];

async function openTagPage(page: Page, width: number) {
  await signInAt(page, width, "library");
  await openNav(page, "影库");
  await importDemoWorks(page, width);
  await page.getByRole("group", { name: "影库分段" }).getByRole("button", { name: "标签", exact: true }).click();
  await expect(page.locator(".mp-lib-tag-group").first()).toBeVisible();
}

async function expectNoOverlap(page: Page) {
  const boxes = await page.locator(".mp-lib-tag-group-heading, .mp-lib-tag-row").evaluateAll((nodes) =>
    nodes.map((node) => {
      const { left, right, top, bottom } = node.getBoundingClientRect();
      return { left, right, top, bottom, label: node.textContent ?? "" };
    }));
  for (let left = 0; left < boxes.length; left += 1) {
    for (let right = left + 1; right < boxes.length; right += 1) {
      const a = boxes[left]!;
      const b = boxes[right]!;
      const overlapWidth = Math.min(a.right, b.right) - Math.max(a.left, b.left);
      const overlapHeight = Math.min(a.bottom, b.bottom) - Math.max(a.top, b.top);
      expect(overlapWidth > 0.5 && overlapHeight > 0.5, `${a.label} overlaps ${b.label}`).toBe(false);
    }
  }
}

for (const [width, height] of [[1440, 900], [980, 720]] as const) {
  test(`lc92 tag groups at ${width}x${height}`, async ({ page }) => {
    await openTagPage(page, width);
    const headings = page.locator(".mp-lib-tag-group-heading");
    await expect(headings).toHaveCount(HEADINGS.length);
    expect(await headings.locator(".mp-lib-tag-group-name").allTextContents()).toEqual(HEADINGS);
    expect(await headings.locator(".mp-lib-tag-group-count").allTextContents()).toEqual(COUNTS);
    await expectNoOverlap(page);
    await shoot(page, `lc92-tags-${width}x${height}.png`);

    await page.getByRole("group", { name: "影库分段" }).getByRole("button", { name: "作品", exact: true }).click();
    await page.locator(".mp-library-entity-pickers").getByRole("button", { name: /^标签/ }).click();
    const menu = page.getByRole("menu", { name: "标签筛选" });
    await expect(menu).toBeVisible();
    await expect(menu.locator(".mp-library-facet-group-heading")).toHaveText(HEADINGS);
    const box = (await menu.boundingBox())!;
    expect(box.x).toBeGreaterThanOrEqual(0);
    expect(box.y).toBeGreaterThanOrEqual(0);
    expect(box.x + box.width).toBeLessThanOrEqual(width + 0.5);
    expect(box.y + box.height).toBeLessThanOrEqual(height + 0.5);
    await shoot(page, `lc92-picker-${width}x${height}.png`);
  });
}
