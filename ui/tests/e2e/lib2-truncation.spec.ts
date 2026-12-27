import { expect, test, type Page } from "@playwright/test";
import { showCollectionTreeIfNeeded } from "./helpers/library";

const LONG_COLLECTION = "这是一个用于验证片单名称单行截断与完整标题提示的超长片单名称并且继续延伸确保它一定会溢出可用宽度";
const LONG_WORK = "这是一个用于验证作品海报标题两行截断而详情页完整显示的超长作品名称并且继续延伸确保它一定会溢出海报卡宽度";

const stage = (page: Page) => page.locator(".mp-cinema-stage");
const styleOf = (locator: ReturnType<Page["locator"]>) => locator.evaluate((element) => {
  const style = window.getComputedStyle(element);
  return {
    lineClamp: (style as CSSStyleDeclaration & { webkitLineClamp: string }).webkitLineClamp,
    whiteSpace: style.whiteSpace,
    textOverflow: style.textOverflow,
    overflowX: getComputedStyle(element).overflow,
    clippedWidth: element.scrollWidth > element.clientWidth + 1,
    clippedHeight: element.scrollHeight > element.clientHeight + 1,
  };
});

async function start(page: Page, width: number) {
  await page.setViewportSize({ width, height: width === 980 ? 720 : 900 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("/?scenario=col3-cinema&chrome=hidden&delayMs=0&driveTest=1", { timeout: 15_000 });
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
  await page.getByRole("button", { name: "影库", exact: true }).click();
  await page.getByRole("button", { name: "片单", exact: true }).click();
  // L13 (H0 review): the hosted overview H1 is 全部片单; the eyebrow names the section 我的片单.
  await expect(stage(page).getByRole("heading", { name: "全部片单", exact: true, level: 2 })).toBeVisible();
}

for (const width of [1440, 980]) {
  test(`lib2_7_collection_names_truncate at ${width}`, async ({ page }) => {
    await start(page, width);

    // A long collection name: the tree row, the overview card and the page title
    // stay on one line with an ellipsis and keep the full name in `title`.
    await showCollectionTreeIfNeeded(page, width);
    const tree = page.getByRole("region", { name: "片单树" });
    await tree.getByRole("button", { name: "新建片单", exact: true }).click();
    await page.getByRole("textbox", { name: "片单名称" }).fill(LONG_COLLECTION);
    await page.getByRole("textbox", { name: "片单名称" }).press("Enter");
    const treeRow = page.getByRole("treeitem", { name: LONG_COLLECTION });
    await expect(treeRow).toBeVisible();
    expect(await treeRow.locator(".mp-collection-tree-name").getAttribute("title")).toBe(LONG_COLLECTION);
    expect((await styleOf(treeRow.locator(".mp-collection-tree-name span"))).clippedWidth).toBe(true);
    if (width <= 1024) {
      await page.getByRole("button", { name: "收起片单树" }).focus();
      await page.keyboard.press("Escape");
      await expect(page.getByRole("tree", { name: "片单树" })).toHaveCount(0);
    }

    const overviewName = page.locator(".mp-collection-overview-name").filter({ hasText: LONG_COLLECTION });
    await expect(overviewName).toBeVisible();
    expect(await overviewName.getAttribute("title")).toBe(LONG_COLLECTION);
    expect((await styleOf(overviewName)).clippedWidth).toBe(true);

    await page.locator(".mp-collection-overview-card").filter({ hasText: LONG_COLLECTION }).dblclick();
    const pageTitle = stage(page).getByRole("heading", { name: LONG_COLLECTION, exact: true, level: 2 });
    await expect(pageTitle).toBeVisible();
    expect(await pageTitle.getAttribute("title")).toBe(LONG_COLLECTION);
    const titleStyle = await styleOf(pageTitle);
    expect(titleStyle.whiteSpace).toBe("nowrap");
    expect(titleStyle.textOverflow).toBe("ellipsis");
    expect(titleStyle.clippedWidth).toBe(true);

    // Back to 片单, then open 私人影库 and rename a work to a long name.
    await stage(page).getByRole("button", { name: "我的片单", exact: true }).click();
    await stage(page).getByRole("button", { name: /^私人影库 .*部作品/ }).dblclick();
    await expect(stage(page).getByRole("heading", { name: "私人影库", exact: true, level: 2 })).toBeVisible();
    await page.evaluate((name) => window.previewDriveChangeTest?.changeCinemaFolder?.("col3-work-2", { name }), LONG_WORK);

    const posterTitle = page.locator(`.mp-work-poster-title[title="${LONG_WORK}"]`);
    await expect.poll(async () => {
      if (await posterTitle.count()) return true;
      await page.locator(".mp-collections-scroll").evaluate((element) => { element.scrollTop += Math.max(240, element.clientHeight - 160); });
      return false;
    }, { timeout: 10_000, intervals: [120] }).toBe(true);
    const posterStyle = await styleOf(posterTitle.first());
    expect(posterStyle.lineClamp).toBe("2");
    expect(posterStyle.clippedHeight).toBe(true);

    // UIF shell item 7 (supersedes LIB2-7): the work detail h1 carries the shared
    // two-line clamp entry point and keeps the full name in `title`.
    await posterTitle.first().dblclick();
    const workTitle = stage(page).getByRole("heading", { name: LONG_WORK, exact: true, level: 1 });
    await expect(workTitle).toBeVisible();
    expect(await workTitle.textContent()).toBe(LONG_WORK);
    expect(await workTitle.getAttribute("title")).toBe(LONG_WORK);
    const workStyle = await styleOf(workTitle);
    expect(workStyle.lineClamp).toBe("2");
    expect(workStyle.whiteSpace).toBe("normal");
    expect(workStyle.clippedHeight).toBe(true);
  });
}
