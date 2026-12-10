import { expect, test } from "@playwright/test";

test("R57 UI geometry: U3 single-line folder title, U4 viewer stage/chrome, U5 sticky selection capsule", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("/?scenario=m2&chrome=hidden&delayMs=0");
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();

  // U5: the selection bar stays fixed in the same place while the list scrolls.
  const firstOption = page.getByRole("option").first();
  await firstOption.click();
  const selectionBar = page.locator(".mp-selection-bar[data-open='true']");
  await expect(selectionBar).toBeVisible();
  await expect(selectionBar).toHaveCSS("position", "fixed");
  await expect(page.locator(".mp-selection-header").getByText("已选 1 项")).toBeVisible();
  const clearBtn = page.locator(".mp-selection-header").getByRole("button", { name: "取消选择" });
  await expect(clearBtn).toBeVisible();

  const mainColBox = await page.locator(".mp-main-col").boundingBox();
  const selectionBarBoxBefore = await selectionBar.boundingBox();
  const clearBoxBefore = await clearBtn.boundingBox();
  expect(mainColBox).not.toBeNull();
  expect(selectionBarBoxBefore).not.toBeNull();
  expect(clearBoxBefore).not.toBeNull();
  expect(selectionBarBoxBefore!.x).toBeGreaterThanOrEqual(mainColBox!.x + 16 - 0.5);
  expect(selectionBarBoxBefore!.x + selectionBarBoxBefore!.width).toBeLessThanOrEqual(mainColBox!.x + mainColBox!.width - 16 + 0.5);
  expect(clearBoxBefore!.x + clearBoxBefore!.width).toBeLessThanOrEqual(
    mainColBox!.x + mainColBox!.width - 16 + 0.5,
  );

  await page.getByTestId("content-scroll").evaluate((node) => {
    node.scrollTop = 600;
    node.dispatchEvent(new Event("scroll"));
  });
  await expect(selectionBar).toBeVisible();
  const selectionBarBoxAfter = await selectionBar.boundingBox();
  expect(selectionBarBoxAfter).not.toBeNull();
  expect(Math.abs(selectionBarBoxAfter!.x - selectionBarBoxBefore!.x)).toBeLessThanOrEqual(0.5);
  expect(Math.abs(selectionBarBoxAfter!.y - selectionBarBoxBefore!.y)).toBeLessThanOrEqual(0.5);

  // U3: long folder title stays single-line with ellipsis + tooltip, breadcrumb directly below without reserved second-line gap.
  await page.getByRole("option", { name: /旅行照片/ }).dblclick();
  const breadcrumb = page.getByRole("navigation", { name: "目录路径" });
  await expect(breadcrumb).toBeVisible();
  await page.evaluate(() => {
    const h1 = document.querySelector<HTMLElement>(".mp-page-title");
    if (h1) {
      const longName = "这是一个非常非常长长长长长长长长长长长长长长长长长长长长的文件夹名称_用来测试单行省略号和间距";
      h1.textContent = longName;
      h1.title = longName;
    }
  });
  const titleMetrics = await page.evaluate(() => {
    const h1 = document.querySelector<HTMLElement>(".mp-page-title")!;
    const crumb = document.querySelector<HTMLElement>(".mp-breadcrumb-row")!;
    const header = document.querySelector<HTMLElement>(".mp-content-header")!;
    const style = getComputedStyle(h1);
    return {
      titleHeight: h1.getBoundingClientRect().height,
      titleBottom: h1.getBoundingClientRect().bottom,
      crumbTop: crumb.getBoundingClientRect().top,
      headerGap: Number.parseFloat(getComputedStyle(header).rowGap),
      whiteSpace: style.whiteSpace,
      textOverflow: style.textOverflow,
      hasTitleAttr: Boolean(h1.getAttribute("title")),
    };
  });
  expect(titleMetrics.whiteSpace).toBe("nowrap");
  expect(titleMetrics.textOverflow).toBe("ellipsis");
  expect(titleMetrics.hasTitleAttr).toBe(true);
  expect(titleMetrics.titleHeight).toBeLessThanOrEqual(24);
  expect(titleMetrics.crumbTop - titleMetrics.titleBottom).toBeLessThanOrEqual(titleMetrics.headerGap + 10);

  // U4: image viewer stage ends above toolbar band, toolbar sits above filmstrip, fit recomputes on resize.
  await page.setViewportSize({ width: 1320, height: 860 });
  await page.goto("/?scenario=viewer-portrait&chrome=hidden&delayMs=0");
  await expect(page.getByText("3024 × 4032")).toBeVisible();
  // UI-R72 (44b7a635) restored the filmstrip group arrows on purpose: the portrait scenario has
  // 6 items = 2 groups, so both arrows render, the leading one disabled at the first group.
  const prevGroup = page.getByRole("button", { name: "上一组" });
  const nextGroup = page.getByRole("button", { name: "下一组" });
  await expect(prevGroup).toHaveCount(1);
  await expect(nextGroup).toHaveCount(1);
  await expect(prevGroup).toBeDisabled();
  await expect(nextGroup).toBeEnabled();

  const zoomBefore = await page.locator(".mp-viewer-zoom-label").innerText();
  const stageBox = await page.locator(".mp-viewer-stage").boundingBox();
  const toolbarBox = await page.getByRole("toolbar", { name: "图片工具" }).boundingBox();
  const filmBox = await page.getByRole("region", { name: "缩略图胶片" }).boundingBox();
  expect(stageBox!.y + stageBox!.height).toBeLessThanOrEqual(filmBox!.y + 0.5);
  expect(toolbarBox!.y).toBeGreaterThanOrEqual(filmBox!.y - 0.5);
  expect(toolbarBox!.y + toolbarBox!.height).toBeLessThanOrEqual(filmBox!.y + filmBox!.height + 0.5);

  // UI-R72: 下一组 pages the thumbnail window only — the current item (page label) is unchanged.
  await nextGroup.click();
  await expect(prevGroup).toBeEnabled();
  await expect(page.getByText("1 / 6")).toBeVisible();

  await page.setViewportSize({ width: 980, height: 640 });
  await expect.poll(() => page.locator(".mp-viewer-zoom-label").innerText()).not.toBe(zoomBefore);
});
