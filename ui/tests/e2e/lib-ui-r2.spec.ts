import { expect, test, type Locator, type Page } from "@playwright/test";
import { openLibraryImport } from "./helpers/library";

async function enterLibrary(page: Page, width: number): Promise<void> {
  await page.setViewportSize({ width, height: width === 980 ? 720 : 900 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("/?scenario=library&chrome=hidden&delayMs=0", { timeout: 15_000 });
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await page.getByRole("button", { name: "影库", exact: true }).click();
  await expect(page.getByRole("heading", { name: "影库", exact: true })).toBeVisible();
}

async function importRoots(page: Page, width: number): Promise<void> {
  await openLibraryImport(page, width);
  const dialog = page.getByRole("dialog", { name: "导入到影库" });
  await expect(dialog).toBeVisible();
  await dialog.getByRole("button", { name: "选择 影库示例 A" }).click();
  await dialog.getByRole("button", { name: "选择 影库示例 B" }).click();
  await dialog.getByRole("button", { name: "导入", exact: true }).click();
  await expect(page.locator(".mp-work-poster-card").first()).toBeVisible();
  // The wall reloads and re-sorts when the import finishes; wait for that settle point (same as
  // lib1-home) so a double-click never lands on a card that is still moving.
  await expect(page.getByText(/发现 40 部作品/)).toBeVisible();
}

async function openWork(page: Page, id: string): Promise<void> {
  const card = page.locator(`.mp-work-poster-card[data-work-id="${id}"]`);
  // FB-06 (user 2026-12-19): the bottom-centre slot holds the toast / selection tray, so bring the
  // card to the middle of the viewport instead of the bottom edge before double-clicking it.
  await card.evaluate((node) => node.scrollIntoView({ block: "center" }));
  await page.waitForTimeout(150);
  await card.locator(".mp-work-poster-title").dblclick();
  await expect(page.locator(".mp-work-cover")).toBeVisible();
}

async function coverRatio(page: Page): Promise<number> {
  const value = await page.locator(".mp-work-cover").evaluate((node) => node.style.getPropertyValue("--cover-ratio"));
  return Number.parseFloat(value);
}

async function backToWall(page: Page): Promise<void> {
  await page.getByTestId("library-content-panel").getByRole("navigation", { name: "面包屑" }).getByRole("button").first().click();
  await expect(page.locator(".mp-work-poster-wall")).toBeVisible();
}

async function cardOffset(card: Locator): Promise<number> {
  return card.evaluate((node) => {
    const panel = node.closest(".mp-library-panel") as HTMLElement;
    return node.getBoundingClientRect().top - panel.getBoundingClientRect().top;
  });
}

async function textLeft(locator: Locator): Promise<number> {
  return locator.evaluate((node) => {
    const range = document.createRange();
    range.selectNodeContents(node);
    return range.getBoundingClientRect().left;
  });
}

async function boxHeightAndRadius(locator: Locator): Promise<{ height: number; radius: string }> {
  return locator.evaluate((node) => ({
    height: node.getBoundingClientRect().height,
    radius: window.getComputedStyle(node).borderRadius,
  }));
}

test("lur2_work_page_fits_one_screen_1440", async ({ page }) => {
  test.setTimeout(90_000);
  const runtimeErrors: string[] = [];
  page.on("pageerror", (error) => runtimeErrors.push(error.stack ?? error.message));
  await enterLibrary(page, 1440);
  await importRoots(page, 1440);
  const panel = page.getByTestId("library-content-panel");

  // LUR2-1/R14: landscape cover (800×538) — frame keeps the natural ratio and
  // the first video row stays inside the 1440×900 screen.
  await openWork(page, "lib-work-40");
  await expect.poll(() => coverRatio(page)).toBeGreaterThan(1.4);
  expect(Math.abs((await coverRatio(page)) - 800 / 538)).toBeLessThan(0.02);
  const coverBox = (await page.locator(".mp-work-cover").boundingBox())!;
  expect(Math.abs(coverBox.width / coverBox.height - 800 / 538)).toBeLessThan(0.03);
  const reel = panel.locator(".mp-work-reel").first();
  await expect(reel).toBeVisible();
  const reelBox = (await reel.boundingBox())!;
  expect(reelBox.y).toBeGreaterThanOrEqual(0);
  expect(reelBox.y + reelBox.height).toBeLessThanOrEqual(900);
  expect(await panel.evaluate((node) => node.scrollWidth <= node.clientWidth + 1)).toBe(true);

  await backToWall(page);

  // Portrait cover (420×600) is capped at 480 px and centred; the video row is
  // still on the first screen.
  await openWork(page, "lib-work-39");
  await expect.poll(() => coverRatio(page)).toBeLessThan(1);
  expect(Math.abs((await coverRatio(page)) - 420 / 600)).toBeLessThan(0.02);
  const portraitBox = (await page.locator(".mp-work-cover").boundingBox())!;
  expect(portraitBox.height).toBeLessThanOrEqual(481);
  expect(Math.abs(portraitBox.width / portraitBox.height - 420 / 600)).toBeLessThan(0.03);
  const portraitReel = (await panel.locator(".mp-work-reel").first().boundingBox())!;
  expect(portraitReel.y + portraitReel.height).toBeLessThanOrEqual(900);
  expect(runtimeErrors).toEqual([]);

  // R14: 980×720 only has to avoid overflow.
  await backToWall(page);
  await page.setViewportSize({ width: 980, height: 720 });
  await openWork(page, "lib-work-39");
  await expect.poll(() => coverRatio(page)).toBeLessThan(1);
  expect(await panel.evaluate((node) => node.scrollWidth <= node.clientWidth + 1)).toBe(true);
  expect(runtimeErrors).toEqual([]);
});

test("lur2_incomplete_card_icon_visible", async ({ page }) => {
  test.setTimeout(90_000);
  for (const width of [1440, 980]) {
    await enterLibrary(page, width);
    await importRoots(page, width);
    await openWork(page, "lib-work-40");
    const card = page.locator('[data-testid="incomplete-writes"]');
    await expect(card).toBeVisible();
    await expect(card).toContainText("写入未完成");
    const icon = await card.evaluate((node) => {
      const style = window.getComputedStyle(node, "::before");
      return { content: style.content, width: style.width, height: style.height, background: style.backgroundColor };
    });
    expect(icon.content).toContain("!");
    expect(Number.parseFloat(icon.width)).toBeGreaterThanOrEqual(16);
    expect(Number.parseFloat(icon.height)).toBeGreaterThanOrEqual(16);
    expect(icon.background).not.toBe("rgba(0, 0, 0, 0)");
  }
});

for (const width of [1440, 980]) {
  test(`lur2_r4_wall_restore_end_to_end at ${width}`, async ({ page }) => {
    test.setTimeout(90_000);
    const runtimeErrors: string[] = [];
    page.on("pageerror", (error) => runtimeErrors.push(error.stack ?? error.message));
    await enterLibrary(page, width);
    await importRoots(page, width);
    const panel = page.getByTestId("library-content-panel");
    await panel.evaluate((node) => {
      node.scrollTop = Math.min(node.scrollHeight - node.clientHeight, 1500);
    });
    await page.waitForTimeout(400);
    expect(await panel.evaluate((node) => node.scrollTop)).toBeGreaterThan(600);

    // Pick a card that is fully inside the panel viewport: a partly hidden
    // card makes Playwright scroll before the double click, which would move
    // the very offset we are about to record.
    const picked = await page.evaluate(() => {
      const panel = document.querySelector('[data-testid="library-content-panel"]') as HTMLElement;
      const panelTop = panel.getBoundingClientRect().top;
      const center = panel.clientHeight / 2;
      let best: { id: string; offset: number } | null = null;
      let bestDistance = Number.POSITIVE_INFINITY;
      for (const card of Array.from(document.querySelectorAll<HTMLElement>(".mp-work-poster-wall .mp-work-poster-card"))) {
        const rect = card.getBoundingClientRect();
        const offset = rect.top - panelTop;
        if (offset < 24 || offset + rect.height > panel.clientHeight - 40) continue;
        const distance = Math.abs(offset + rect.height / 2 - center);
        if (distance < bestDistance) {
          bestDistance = distance;
          best = { id: card.dataset.workId ?? "", offset };
        }
      }
      return best;
    });
    expect(picked).not.toBeNull();
    const targetId = picked!.id;
    const target = page.locator(`.mp-work-poster-wall .mp-work-poster-card[data-work-id="${targetId}"]`);
    await expect(target).toBeVisible();
    const offsetBefore = await cardOffset(target);
    expect(offsetBefore).toBeGreaterThanOrEqual(24);

    // 影库 crumb return: the same card sits at the same viewport offset and owns focus.
    // The id also exists on the 继续观看 shelf, so the restored copy must be the wall's.
    await target.locator(".mp-work-poster-title").dblclick();
    await expect(page.locator(".mp-work-cover")).toBeVisible();
    await page.getByRole("navigation", { name: "面包屑" }).getByRole("button", { name: "影库", exact: true }).click();
    const restored = page.locator(`.mp-work-poster-wall .mp-work-poster-card[data-work-id="${targetId}"]`);
    await expect(restored).toBeVisible();
    await expect.poll(async () => Math.abs((await cardOffset(restored)) - offsetBefore)).toBeLessThanOrEqual(8);
    await expect(restored).toBeFocused();

    // Alt+← return repeats the restore.
    await restored.locator(".mp-work-poster-title").dblclick();
    await expect(page.locator(".mp-work-cover")).toBeVisible();
    await page.keyboard.press("Alt+ArrowLeft");
    const again = page.locator(`.mp-work-poster-wall .mp-work-poster-card[data-work-id="${targetId}"]`);
    await expect(again).toBeVisible();
    await expect.poll(async () => Math.abs((await cardOffset(again)) - offsetBefore)).toBeLessThanOrEqual(8);
    await expect(again).toBeFocused();
    expect(runtimeErrors).toEqual([]);
  });
}

test("lur2_13_sort_heading_aligned_and_bold", async ({ page }) => {
  test.setTimeout(90_000);
  await enterLibrary(page, 1440);
  await importRoots(page, 1440);
  await page.locator(".mp-library-facets .mp-sort-trigger").click();
  const heading = page.locator(".mp-sort-heading");
  await expect(heading).toBeVisible();
  const weight = await heading.evaluate((node) => Number(window.getComputedStyle(node).fontWeight));
  expect(weight).toBeGreaterThanOrEqual(600);
  const firstItem = page.getByRole("menuitemradio").first();
  await expect(firstItem).toBeVisible();
  const headingLeft = await textLeft(heading);
  const itemLeft = await textLeft(firstItem);
  expect(Math.abs(headingLeft - itemLeft)).toBeLessThanOrEqual(1);
});

test("lur2_14_library_pickers_match_toolbar_button", async ({ page }) => {
  test.setTimeout(90_000);
  await enterLibrary(page, 1440);
  await importRoots(page, 1440);
  // CONS-R16 (2026-12-15): the four entity pickers are the shared MenuTrigger, so
  // they match the sort trigger's 36 px / --radius-control geometry instead of the chips.
  const picker = await boxHeightAndRadius(page.locator(".mp-library-entity-pickers .mp-menu-trigger").first());
  const sort = await boxHeightAndRadius(page.locator(".mp-library-facets .mp-sort-trigger"));
  expect(Math.abs(picker.height - sort.height)).toBeLessThanOrEqual(0.5);
  expect(picker.radius).toBe(sort.radius);
});

test("lur2_15_library_chips_same_height_as_files", async ({ page }) => {
  test.setTimeout(90_000);
  await enterLibrary(page, 1440);
  await importRoots(page, 1440);
  const libraryHeight = (await boxHeightAndRadius(page.locator(".mp-library-state-chips .mp-filter-chip").first())).height;
  await page.getByRole("button", { name: "全部文件", exact: true }).click();
  const filesHeight = (await boxHeightAndRadius(page.locator(".mp-files-root .mp-filter-chips .mp-filter-chip").first())).height;
  expect(Math.abs(libraryHeight - filesHeight)).toBeLessThanOrEqual(0.5);
});
