import path from "node:path";
import { expect, test, type Page } from "@playwright/test";
import { importDemoWorks, openNav, signInAt } from "./helpers/lc15-pages";

const SHOTS = path.resolve(import.meta.dirname, "../../../.local/runs/r018/shots");
const shot = (page: Page, name: string) => page.screenshot({ path: path.join(SHOTS, name), animations: "disabled" });

for (const width of [1440, 1200, 980]) {
  test(`lc86_library_round_${width}`, async ({ page }) => {
    await signInAt(page, width, "library");
    await openNav(page, "影库");
    await importDemoWorks(page, width);
    const search = page.getByRole("textbox", { name: "搜索番号、片名、演员…" });
    await search.fill("ABP101");
    await expect(page.locator(".mp-work-poster")).toHaveCount(1);
    await expect(page.locator(".mp-library-facet-end > *").last()).toBeInViewport({ ratio: 1 });
    // The numbers of the chips follow the words.
    await expect(page.getByRole("button", { name: /^未刮削/ })).toHaveText("未刮削 0");
    const parts = await page.locator(".mp-library-facets > *").evaluateAll((list) => list.map((item) => {
      const { left, right, top, bottom } = item.getBoundingClientRect();
      return { left, right, top, bottom };
    }));
    parts.forEach((a, index) => parts.slice(index + 1).forEach((b) =>
      expect(a.right <= b.left + 8 || b.right <= a.left + 8 || a.bottom <= b.top + 8 || b.bottom <= a.top + 8).toBe(true)));
    const bar = (await page.locator(".mp-library-facets").boundingBox())!;
    expect(Math.max(...parts.map(({ bottom }) => bottom))).toBeLessThanOrEqual(bar.y + bar.height + 4);
    await shot(page, `lc86-search-${width}.png`);
    await expect(page.locator(".mp-work-poster").first()).toBeVisible();
    await page.locator(".mp-work-poster").first().dblclick();
    const title = await page.locator(".mp-content-title-row:visible").boundingBox();
    const route = await page.locator(".mp-work-route-bar:visible").boundingBox();
    expect(route!.y - (title!.y + title!.height)).toBeCloseTo(16, 0);
    await shot(page, `lc86-route-${width}.png`);
    await page.locator(".mp-work-route-bar:visible button").first().click();
    await expect(search).toHaveValue("ABP101");
    await search.fill("白石ゆな");
    await expect(page.locator(".mp-work-poster").first()).toBeVisible();
    await search.fill("没有匹配的示例文字");
    await expect(page.getByText("没有找到匹配的作品")).toBeVisible();
    await shot(page, `lc86-search-none-${width}.png`);
    await page.getByRole("button", { name: "清除搜索" }).click();
    await expect(search).toHaveValue("");
    await page.getByRole("group", { name: "影库分段" }).getByRole("button", { name: "演员", exact: true }).click();
    await page.getByRole("button", { name: "获取头像" }).click();
    await expect(page.getByText("正在获取头像，可以切换到其他页面")).toBeVisible();
    await shot(page, `lc86-photos-${width}.png`);
  });
}
