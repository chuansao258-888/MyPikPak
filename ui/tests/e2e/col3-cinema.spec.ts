import { expect, test, type Page } from "@playwright/test";
import { mkdirSync } from "node:fs";
import { resolve } from "node:path";

const collection = "私人影库";
const film = "电影作品 02";
const stage = (page: Page) => page.locator(".mp-cinema-stage");
const heading = (page: Page, name: string) => stage(page).getByRole("heading", { name, exact: true, level: 1 });
// LIB-B28: the hosted lists title is an h2 (the library header keeps the page's only h1).
const collectionHeading = (page: Page, name: string) => stage(page).getByRole("heading", { name, exact: true, level: 2 });
const back = (page: Page) => stage(page).getByRole("button", { name: "返回", exact: true });
const shelf = (page: Page, name = collection) => stage(page).getByRole("button", { name: new RegExp(`^${name} .*部作品`) });

async function start(page: Page, width: number, params = "") {
  await page.setViewportSize({ width, height: width === 980 ? 700 : 900 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto(`/?scenario=col3-cinema&chrome=hidden&delayMs=0&driveTest=1${params}`, { timeout: 12_000 });
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
  await page.getByRole("button", { name: "影库", exact: true }).click();
    await page.getByRole("button", { name: "片单", exact: true }).click();
  await expect(collectionHeading(page, "全部片单")).toBeVisible();
  await expect(shelf(page)).toBeVisible();
}

// ca6bbf7d (v0.6.1-beta.1, unified double-click): overview shelf cards, poster cards and child
// collection cards open on double-click; a single click only selects. CONS-R14/LUB-CR-10 asserts
// the selection half of that promise below and in col_3a_open_work_folder_stays_in_collection.
async function wall(page: Page) {
  await shelf(page).dblclick();
  await expect(collectionHeading(page, collection)).toBeVisible();
  await expect(page.locator(".mp-work-poster-card").first()).toBeVisible();
}

// LIB-B04: the hosted 片单 wall viewport is shorter than the old standalone
// page, so virtualized rows beyond the first window need a scroll to mount.
async function posterTitle(page: Page, title: string) {
  const poster = page.locator(".mp-work-poster-title").getByText(title, { exact: true });
  await expect.poll(async () => {
    if (await poster.count()) return true;
    await page.locator(".mp-collections-scroll").evaluate((element) => {
      element.scrollTop += Math.max(240, element.clientHeight - 160);
    });
    return false;
  }, { timeout: 10_000, intervals: [120] }).toBe(true);
  return poster;
}

async function openPoster(page: Page, title = film) {
  await (await posterTitle(page, title)).dblclick();
  await expect(heading(page, title)).toBeVisible();
}

async function openPlain(page: Page, nested = false) {
  await stage(page).getByLabel("在片单中筛选").fill("普通资料夹");
  // A folder opens as a collection route (h2 title), not the work hero.
  await (await posterTitle(page, "普通资料夹")).dblclick();
  await expect(collectionHeading(page, "普通资料夹")).toBeVisible();
  if (nested) {
    await stage(page).getByRole("option", { name: /嵌套资料夹/ }).dblclick();
    await expect(collectionHeading(page, "嵌套资料夹")).toBeVisible();
  }
}

async function screenshot(page: Page, view: string, width: number, variant = "") {
  await expect(page.locator(".mp-login-toast")).toHaveCount(0);
  // C3UI-F17: capture only after viewport thumbnails resolved or a tinted placeholder is showing.
  await page.waitForFunction(() => {
    const notWhite = (element: Element) => {
      const background = getComputedStyle(element).backgroundColor;
      return background !== "rgba(0, 0, 0, 0)" && background !== "rgb(255, 255, 255)";
    };
    const posterReady = (element: Element) => Boolean(element.querySelector("img"))
      || ((element.classList.contains("mp-work-poster--folder")
        || element.classList.contains("mp-work-poster--tint")
        || element.classList.contains("mp-work-poster--frame")) && notWhite(element));
    const stillReady = (element: Element) => Boolean(element.querySelector("img"))
      || (Boolean(element.querySelector(".mp-work-still-placeholder")) && notWhite(element));
    const fanReady = (element: Element) => Boolean(element.querySelector("img"))
      || (element.classList.contains("mp-cinema-fan-placeholder") && notWhite(element));
    return [...document.querySelectorAll(".mp-cinema-stage .mp-work-poster")].every(posterReady)
      && [...document.querySelectorAll(".mp-cinema-stage .mp-work-stills button")].every(stillReady)
      && [...document.querySelectorAll(".mp-cinema-fan > span")].every(fanReady);
  }, undefined, { timeout: 8000 });
  const shotDir = resolve(process.cwd(), process.cwd().endsWith("\\ui") ? "../.shots" : ".shots");
  mkdirSync(shotDir, { recursive: true });
  await page.screenshot({ path: resolve(shotDir, `col4-${view}-${width}${variant ? "-" + variant : ""}.png`), animations: "disabled", timeout: 10_000 });
}

for (const width of [1440, 980]) {
  test(`col_3a_open_work_folder_stays_in_collection at ${width}`, async ({ page }) => {
    await start(page, width);
    const card = shelf(page);
    await expect(card).toBeVisible();
    await expect(card).toContainText("18 部作品");
    await expect(card.locator(".mp-cinema-fan .mp-cover-foreground")).toHaveCount(3);
    const fanFrame = await card.locator(".mp-cinema-fan-frame").nth(1).boundingBox();
    expect(Math.abs(fanFrame!.width - fanFrame!.height * 16 / 9)).toBeLessThanOrEqual(1);
    if (width === 1440) {
      await expect(page.getByRole("tree", { name: "片单树" })).toBeVisible();
      const placeholder = await stage(page).locator(".mp-cinema-fan-placeholder").first().evaluate((element) => getComputedStyle(element).backgroundColor);
      expect(placeholder).not.toBe("rgb(255, 255, 255)");
    }
    await screenshot(page, "overview", width);
    // CONS-R14/LUB-CR-10: a single click selects the collection card and shows
    // the selection summary; only the double click enters it.
    await card.click();
    await expect(card).toHaveAttribute("aria-selected", "true");
    await expect(stage(page).getByText("已选 1 个片单")).toBeVisible();
    await card.dblclick();
    await expect(stage(page).getByText("已选 1 个片单")).toHaveCount(0);
    await expect(page.locator(".mp-work-poster img").first()).toBeVisible();
    await screenshot(page, "wall", width);
    const posterFrame = await page.locator(".mp-work-poster").first().boundingBox();
    expect(Math.abs(posterFrame!.width - posterFrame!.height * 16 / 9)).toBeLessThanOrEqual(1);
    const toggleRight = await stage(page).locator(".mp-view-toggle").evaluate((element) => element.getBoundingClientRect().right);
    const contentRight = await stage(page).evaluate((element) => element.getBoundingClientRect().right - parseFloat(getComputedStyle(element).paddingRight));
    expect(toggleRight).toBeLessThanOrEqual(contentRight + 0.5);
    await openPoster(page);
    await expect(page.getByRole("heading", { name: "视频" })).toBeVisible();
    await expect(page.getByRole("heading", { name: "剧照" })).toBeVisible();
    await expect(stage(page).getByRole("navigation", { name: "片单路径" })).toContainText("私人影库");
    await expect(stage(page).getByLabel("在片单中筛选")).toHaveCount(0);
    await expect(stage(page).getByRole("button", { name: "列表视图" })).toHaveCount(0);
    // COL-3g layered a second sharp image over the hero; this asserts the base grid cover layer
    // still paints its foreground underneath (COL-3g-3, no placeholder flash).
    await expect(stage(page).locator(".mp-work-cover > .mp-cover-image:not(.mp-work-cover-sharp) .mp-cover-foreground")).toBeVisible();
    // LUR2-1/R5 + LUB-CR-15: the hero box follows the sharp original (the
    // 1600×1000 fixture), and the 240×360 grid thumbnail must not pull the
    // ratio back down. (This replaces the old fixed-16:9 expectation.)
    await expect(stage(page).locator(".mp-work-cover-sharp.is-ready")).toBeVisible();
    const workCover = await stage(page).locator(".mp-work-cover").boundingBox();
    expect(Math.abs(workCover!.width / workCover!.height - 1600 / 1000)).toBeLessThanOrEqual(0.02);
    const stageBox = await stage(page).boundingBox();
    const glowBox = await stage(page).locator(".mp-work-glow").boundingBox();
    expect(glowBox!.x).toBeCloseTo(stageBox!.x, 0);
    expect(glowBox!.y).toBeCloseTo(stageBox!.y, 0);
    expect(glowBox!.width).toBeCloseTo(stageBox!.width, 0);
    expect(glowBox!.height).toBeCloseTo(460, 0);
    if (width === 1440) await expect(stage(page).locator(".mp-work-reel-numbers").first()).toBeVisible();
    else await expect(stage(page).locator(".mp-work-reel-numbers").first()).toBeHidden();
    await screenshot(page, "work", width);
    await page.evaluate(() => window.previewDriveChangeTest?.emitForFolder?.("col3-work-2"));
    await expect(page.getByRole("heading", { name: "电影作品 02" })).toBeVisible();
  });
}

test("col_4_reduced_transparency_wall_screenshot", async ({ page }) => {
  await start(page, 1440);
  await page.evaluate(() => document.documentElement.setAttribute("data-reduced-transparency", "true"));
  await wall(page);
  await expect(page.locator(".mp-work-poster .mp-cover-foreground").first()).toBeVisible();
  const mattedBackdrop = page.locator(".mp-work-poster .mp-cover-matte").first();
  await expect(mattedBackdrop).toBeAttached();
  await expect(mattedBackdrop).toHaveCSS("display", "none");
  await screenshot(page, "wall", 1440, "reduced-transparency");
});

for (const variant of ["t100", "t0", "l60b24", "washi", "rt"]) {
  test(`UI-R67d ${variant} appearance on wall and work`, async ({ page }) => {
    await start(page, 1440, variant === "rt" ? "&rt=1" : "");
    if (variant !== "rt") {
      await page.getByRole("button", { name: "设置", exact: true }).click();
      const settings = page.getByRole("dialog", { name: "设置" });
      await settings.getByRole("button", { name: "外观" }).click();
      const slider = async (name: string, value: string) => {
        const control = settings.getByRole("slider", { name });
        await control.fill(value);
        await control.dispatchEvent("change");
        await expect(control).toHaveValue(value);
      };
      if (variant === "t100" || variant === "t0") await slider("界面透明度", variant.slice(1));
      if (variant === "l60b24") {
        await slider("背景亮度", "60");
        await slider("背景模糊", "24");
      }
      if (variant === "washi") {
        const tile = settings.getByRole("button", { name: "金箔和纸" });
        await tile.click();
        await expect(tile).toHaveAttribute("aria-pressed", "true");
      }
      await page.keyboard.press("Escape");
      await expect(settings).toBeHidden();
    }
    await wall(page);
    await expect(stage(page).locator(".mp-work-poster img").first()).toBeVisible();
    await screenshot(page, "wall", 1440, variant);
    await openPoster(page);
    // The appearance variants target the base grid cover layer (the COL-3g sharp layer is
    // covered by col3g-work-cover.spec.ts).
    await expect(stage(page).locator(".mp-work-cover > .mp-cover-image:not(.mp-work-cover-sharp) .mp-cover-foreground")).toBeVisible();
    if (variant === "rt") await expect(stage(page).locator(".mp-work-glow")).toBeHidden();
    // UI-74: the glow belongs to the panel, and at 透明度 100 there is none.
    else await expect(stage(page).locator(".mp-work-glow")).toHaveCSS("opacity", variant === "t100" ? "0" : "0.34");
    await screenshot(page, "work", 1440, variant);
  });
}

test("col_3a_route_keyed_by_collection", async ({ page }) => {
  await start(page, 1440);
  await wall(page);
  await openPlain(page);
  const tree = page.getByRole("tree", { name: "片单树" });
  await tree.getByRole("button", { name: "演员", exact: true }).click();
  await expect(collectionHeading(page, "演员")).toBeVisible();
  await tree.getByRole("button", { name: collection, exact: true }).click();
  await expect(collectionHeading(page, collection)).toBeVisible();
  await expect(stage(page).getByRole("navigation")).not.toContainText("普通资料夹");
});

test("col_3a_back_pops_trail_then_collection", async ({ page }) => {
  await start(page, 1440);
  await wall(page);
  await openPlain(page, true);
  await page.goBack({ timeout: 8000 });
  await expect(collectionHeading(page, "普通资料夹")).toBeVisible();
  await back(page).click();
  await expect(collectionHeading(page, collection)).toBeVisible();
  await page.keyboard.press("Alt+ArrowLeft");
  await expect(collectionHeading(page, "全部片单")).toBeVisible();
  await wall(page);
  await page.goBack({ timeout: 8000 });
  await expect(collectionHeading(page, "全部片单")).toBeVisible();
});

test("col_3a_trashed_or_moved_trail_truncates", async ({ page }) => {
  for (const change of [{ trashed: true }, { parent: null }]) {
    await start(page, 1440);
    await wall(page);
    await openPlain(page, true);
    await page.evaluate((input) => window.previewDriveChangeTest?.changeCinemaFolder?.("col3-nested", input), change);
    await expect(collectionHeading(page, "普通资料夹")).toBeVisible();
    await expect(stage(page).getByText("该文件夹已移动或删除")).toBeVisible();
    await expect(stage(page).getByRole("navigation")).not.toContainText("嵌套资料夹");
  }
});

test("col_3a_renamed_trail_updates", async ({ page }) => {
  await start(page, 1440);
  await wall(page);
  await openPlain(page, true);
  await page.evaluate(() => window.previewDriveChangeTest?.changeCinemaFolder?.("col3-plain", { name: "新资料夹" }));
  await expect(stage(page).getByRole("navigation")).toContainText("新资料夹");
  await expect(collectionHeading(page, "嵌套资料夹")).toBeVisible();
  await expect(stage(page).getByText("该文件夹已移动或删除")).toHaveCount(0);
});

test("col_3a_route_change_clears_selection_focuses_title", async ({ page }) => {
  await start(page, 1440);
  await wall(page);
  const poster = await posterTitle(page, film);
  await poster.click();
  await expect(poster.locator("xpath=ancestor::article")).toHaveAttribute("aria-selected", "true");
  await openPoster(page);
  await expect(heading(page, film)).toBeFocused();
  await back(page).click();
  // LC-82: the opened list has the focus, named like its title, so that PageDown, Home and End move it.
  await expect(collectionHeading(page, collection)).toBeVisible();
  await expect(stage(page).getByRole("region", { name: collection, exact: true })).toBeFocused();
  await expect(stage(page).locator("[aria-selected=true]")).toHaveCount(0);
});

test("lur2_r17_collection_dblclick_leaves_no_selection", async ({ page }) => {
  await start(page, 1440);
  await wall(page);
  const poster = await posterTitle(page, film);
  // LUB-CR-2: the 片单 wall opens on double click and the prior single-click
  // selection (and its floating bar) must be gone once the work page shows.
  await poster.click();
  await expect(page.locator('.mp-shell > .mp-selection-bar[data-open="true"]')).toBeVisible();
  await poster.dblclick();
  await expect(heading(page, film)).toBeVisible();
  await expect(page.locator('.mp-shell > .mp-selection-bar[data-open="true"]')).toHaveCount(0);
  await back(page).click();
  await expect(collectionHeading(page, collection)).toBeVisible();
  await expect(stage(page).locator("[aria-selected='true']")).toHaveCount(0);
});

test("col_3a_reveal_still_navigates_files", async ({ page }) => {
  await start(page, 1440);
  await wall(page);
  await openPoster(page);
  await stage(page).getByRole("option", { name: "剧照 剧照 01.jpg" }).click({ button: "right" });
  await page.getByRole("menuitem", { name: "打开所在文件夹" }).click();
  // The collections page is keep-alive (content.tsx `.mp-collections-keepalive`: display:none +
  // inert once another page is active), so revealing in Files hides the stage rather than
  // unmounting it; it must leave the screen and stop taking input.
  await expect(stage(page)).toBeHidden();
  await expect(page.locator(".mp-collections-keepalive")).toHaveAttribute("inert", "");
  await expect(page.getByRole("listbox", { name: "文件与文件夹列表" }).getByRole("option", { name: /剧照 01.jpg/ })).toHaveAttribute("aria-selected", "true");
});

test("lc103_the_folder_of_the_work_opens_in_files", async ({ page }) => {
  await start(page, 1440);
  await wall(page);
  await openPoster(page);
  await stage(page).getByRole("button", { name: "更多" }).click();
  await page.getByRole("menuitem", { name: "打开所在文件夹" }).click();
  await expect(stage(page)).toBeHidden();
  // The folder itself is open: its files are the list, nothing is selected.
  const list = page.getByRole("listbox", { name: "文件与文件夹列表" });
  await expect(list.getByRole("option", { name: /剧照 01.jpg|\.mp4/ }).first()).toBeVisible();
  await expect(list.locator('[aria-selected="true"]')).toHaveCount(0);
});

test("col_3c_also_in_navigates", async ({ page }) => {
  await start(page, 1440);
  await wall(page);
  await openPoster(page);
  await stage(page).getByRole("button", { name: "演员 / 周屿" }).click();
  await expect(collectionHeading(page, "周屿")).toBeVisible();
});

test("col_3e_view_toggle_persists", async ({ page }) => {
  await start(page, 1440);
  await wall(page);
  await stage(page).getByRole("button", { name: "列表视图" }).click();
  await back(page).click();
  await shelf(page, "演员").dblclick();
  await expect(stage(page).getByRole("button", { name: "网格视图" })).toHaveAttribute("aria-pressed", "true");
  await back(page).click();
  await wallFromShelf(page);
  await expect(stage(page).getByRole("button", { name: "列表视图" })).toHaveAttribute("aria-pressed", "true");
});

async function wallFromShelf(page: Page) {
  await shelf(page).dblclick();
  await expect(collectionHeading(page, collection)).toBeVisible();
}

test("col_3e_revisit_wall_zero_thumbnail_requests", async ({ page }) => {
  await start(page, 1440);
  await wallFromShelf(page);
  const firstPoster = stage(page).locator(".mp-work-poster").first();
  await expect(firstPoster.locator("img")).toBeVisible();
  const before = await page.evaluate(() => window.previewDriveTest!.thumbnailCalls.length);
  expect(before).toBeGreaterThan(0);
  await back(page).click();
  await expect(collectionHeading(page, "全部片单")).toBeVisible();
  await wallFromShelf(page);
  await expect(firstPoster.locator("img")).toBeVisible();
  await page.waitForFunction(() => document.querySelectorAll(".mp-work-poster img").length >= 8, undefined, { timeout: 5000 });
  expect(await page.evaluate(() => window.previewDriveTest!.thumbnailCalls.length)).toBe(before);
});
