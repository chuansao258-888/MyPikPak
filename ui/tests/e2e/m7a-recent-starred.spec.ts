import { expect, test, type Page } from "@playwright/test";

const VIEWPORT_WIDTH = Number(process.env.MYPIKPAK_E2E_WIDTH ?? 1440);

async function signIn(page: Page, searchState?: string) {
  await page.setViewportSize({ width: VIEWPORT_WIDTH, height: 900 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  const state = searchState ? `&searchState=${searchState}` : "";
  await page.goto(`/?scenario=m7a&chrome=hidden&delayMs=0${state}`);
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
}

const nav = (page: Page) => page.getByRole("navigation", { name: "主导航" });

test("sidebar facets load through listFacet, paginate and share the browse surfaces", async ({ page }) => {
  await signIn(page);
  await nav(page).getByRole("button", { name: "最近添加" }).click();
  await expect(page.getByRole("heading", { name: "最近添加" })).toBeVisible();
  const firstPage = page.getByRole("listbox", { name: "文件与文件夹列表" });
  // FE-D10 continuation: the tail sentinel keeps loading until the facet is exhausted.
  await expect(page.locator("[data-pagination-status]")).toHaveAttribute("data-pagination-status", "exhausted");
  const options = firstPage.getByRole("option");
  await expect.poll(() => options.evaluateAll((elements) =>
    elements.length > 0 && elements.every((element) => element.getAttribute("aria-setsize") === "32"),
  )).toBe(true);
  await options.first().focus();
  await page.keyboard.press("End");
  const lastOption = firstPage.locator('[role="option"][aria-posinset="32"]');
  await expect(lastOption).toBeVisible();
  await page.getByTestId("content-scroll").evaluate((node) => {
    node.scrollTop = 0;
    node.dispatchEvent(new Event("scroll"));
  });
  await expect(firstPage.getByRole("option", { name: /海边日记/ })).toBeVisible();
  // Detail overlay works inside facets (shared browse surface).
  await firstPage.getByRole("option", { name: /海边日记/ }).click();
  await page.getByRole("button", { name: "详细信息" }).click();
  await expect(page.getByRole("dialog", { name: "详细信息" })).toBeVisible();
});

test("un-starring inside 已加星标 removes the row immediately", async ({ page }) => {
  await signIn(page);
  await nav(page).getByRole("button", { name: "已加星标" }).click();
  const list = page.getByRole("listbox", { name: "文件与文件夹列表" });
  await expect(list.getByRole("option", { name: /拍摄清单/ })).toBeVisible();
  await list.getByRole("option", { name: /拍摄清单/ }).click();
  await page.getByRole("button", { name: "取消星标" }).click();
  await expect(list.getByRole("option", { name: /拍摄清单/ })).toHaveCount(0);
});

test("UX-04-R2 recent and starred selection actions are present in single and multi context menus", async ({ page }) => {
  await signIn(page);
  for (const facet of ["最近添加", "已加星标"]) {
    await nav(page).getByRole("button", { name: facet }).click();
    const list = page.getByRole("listbox", { name: "文件与文件夹列表" });
    const rows = list.getByRole("option");
    const first = rows.first();
    const second = rows.nth(1);
    await first.click();
    const bar = page.locator(".mp-selection-bar[data-open='true']");
    const context = async () => {
      const names = await bar.locator("button").evaluateAll((buttons) => buttons.map((button) =>
        button.getAttribute("aria-label") ?? button.getAttribute("title")));
      await first.click({ button: "right" });
      const menu = page.getByRole("menu", { name: "条目操作" });
      await expect(menu).toBeVisible();
      const menuNames = (await menu.getByRole("menuitem").allTextContents()).map((name) => name.trim());
      expect(menuNames).toEqual(expect.arrayContaining(names));
      await page.keyboard.press("Escape");
      await expect(menu).toHaveCount(0);
    };
    await context();
    await second.click({ modifiers: ["Control"] });
    await context();
  }
});

test("m7a: a folder inside a facet stays in the facet with facet crumbs (BRW-B16)", async ({ page }) => {
  await signIn(page);
  await nav(page).getByRole("button", { name: "最近添加" }).click();
  const list = page.getByRole("listbox", { name: "文件与文件夹列表" });
  const folder = list.getByRole("option", { name: /旅行照片/ });
  await expect(folder).toBeVisible();
  await folder.dblclick();
  // BRW-B16.1: the facet tab keeps its highlight; the folder lists its children.
  await expect(nav(page).getByRole("button", { name: "最近添加" })).toHaveAttribute("aria-current", "page");
  await expect(list.getByRole("option", { name: /灯塔远眺/ })).toBeVisible();
  // BRW-B16.2: the title row shows the folder; the crumb trail starts at the facet, never 全部文件.
  await expect(page.getByRole("heading", { name: "旅行照片", exact: true }).first()).toBeVisible();
  const crumbs = page.getByRole("navigation", { name: "目录路径" });
  await expect(crumbs.getByRole("button", { name: "最近添加" })).toBeVisible();
  await expect(crumbs.getByRole("button", { name: "全部文件" })).toHaveCount(0);
  // The facet-root crumb returns to the facet list.
  await crumbs.getByRole("button", { name: "最近添加" }).click();
  await expect(page.getByRole("heading", { name: "最近添加", exact: true })).toBeVisible();
  await expect(folder).toBeVisible();
});

test("the shared M-04 indicator serves facet navigation (single plate, no duplicate)", async ({ page }) => {
  await signIn(page);
  const indicator = nav(page).locator(".mp-nav-indicator");
  await expect(indicator).toHaveCount(1);
  const before = await indicator.evaluate((element) => element.style.transform);
  await nav(page).getByRole("button", { name: "已加星标" }).click();
  await expect(page.getByRole("heading", { name: "已加星标" })).toBeVisible();
  await expect(async () => {
    const after = await indicator.evaluate((element) => element.style.transform);
    expect(after).not.toBe(before);
  }).toPass();
  await expect(indicator).toHaveCount(1);
});
