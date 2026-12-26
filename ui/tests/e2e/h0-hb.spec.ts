import { expect, test, type Page } from "@playwright/test";
import { openLibraryImport, revealInScrapeList } from "./helpers/library";

// H0 adversarial review, lane H-B (floating layers, scrape panel, collections,
// clip popup). These assertions are the geometry contracts a unit test cannot
// prove: 1440×900 and 980×720 bounding boxes, visibility and non-overlap.

const overlaps = (a: { x: number; y: number; width: number; height: number }, b: typeof a) =>
  a.x < b.x + b.width && b.x < a.x + a.width && a.y < b.y + b.height && b.y < a.y + a.height;

async function openLibrary(page: Page, width: number): Promise<void> {
  await page.setViewportSize({ width, height: width === 980 ? 720 : 900 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("/?scenario=library&chrome=hidden&delayMs=0", { timeout: 15_000 });
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await page.getByRole("button", { name: "影库", exact: true }).click();
  await expect(page.getByTestId("library-content-panel")).toBeVisible();
}

async function importSeeds(page: Page, width: number): Promise<void> {
  await openLibraryImport(page, width);
  const dialog = page.getByRole("dialog", { name: "导入到影库" });
  for (const name of ["A", "B"]) await dialog.getByRole("button", { name: `选择 影库示例 ${name}` }).click();
  await dialog.getByRole("button", { name: "导入", exact: true }).click();
  await expect(page.locator(".mp-work-poster-card").first()).toBeVisible();
}

async function openSeededWork(page: Page): Promise<void> {
  // 影库示例作品 40 carries the seeded incomplete write (lib-work-40). LUR2-12:
  // 最近加入 is gone, so the card is the wall's first one (added order).
  await page.locator('.mp-work-poster-card[data-work-id="lib-work-40"] .mp-work-poster-title').dblclick();
  await expect(page.locator(".mp-work-actions")).toBeVisible();
}

for (const width of [1440, 980]) {
  test(`h0_hb facet menu and scrape drawer geometry at ${width}`, async ({ page }) => {
    const runtimeErrors: string[] = [];
    page.on("pageerror", (error) => runtimeErrors.push(error.message));
    await openLibrary(page, width);
    await importSeeds(page, width);
    const viewport = page.viewportSize()!;

    // L02: the facet menu is clamped inside the viewport (it flips above the
    // trigger when the remaining space below is too small) and scrolls.
    await page.locator(".mp-library-entity-pickers button").first().click();
    const menu = page.locator(".mp-library-facet-menu");
    await expect(menu).toBeVisible();
    const menuBox = (await menu.boundingBox())!;
    expect(menuBox.y).toBeGreaterThanOrEqual(0);
    expect(menuBox.y + menuBox.height).toBeLessThanOrEqual(viewport.height - 7);
    expect(menuBox.x).toBeGreaterThanOrEqual(0);
    expect(menuBox.x + menuBox.width).toBeLessThanOrEqual(viewport.width);
    const capped = await menu.evaluate((node) => window.getComputedStyle(node).maxHeight);
    expect(capped).not.toBe("none");
    await page.keyboard.press("Escape");
    await expect(menu).toHaveCount(0);

    // L16: the drawer starts below the header row, keeps a ✕ and dims the column.
    await page.getByRole("button", { name: "刮削全部未刮削" }).click();
    const panel = page.getByRole("complementary", { name: "刮削预览" });
    await expect(panel.getByText("6 / 6")).toBeVisible();
    const header = page.locator(".mp-library-page .mp-content-header").first();
    const headerBox = (await header.boundingBox())!;
    const panelBox = (await panel.boundingBox())!;
    expect(panelBox.y).toBeGreaterThanOrEqual(headerBox.y + headerBox.height - 1);
    const scrim = page.locator(".mp-scrape-scrim");
    await expect(scrim).toHaveCount(1);
    const scrimBox = (await scrim.boundingBox())!;
    expect(scrimBox.y).toBeGreaterThanOrEqual(headerBox.y + headerBox.height - 1);
    await expect(panel.getByRole("button", { name: "关闭", exact: true })).toBeVisible();

    // L17: a scrolling list shows 还有 N 项 (and never when everything fits).
    const list = panel.locator(".mp-scrape-scroll");
    const overflow = await list.evaluate((node) => node.scrollHeight > node.clientHeight + 1);
    const more = panel.locator(".mp-scrape-more");
    if (overflow) {
      await expect(more).toBeVisible();
      await expect(more).toHaveText(/还有 \d+ 项/);
    } else {
      await expect(more).toHaveCount(0);
    }

    // L18: 无官方封面 is a warning badge with an icon, not the 匹配 success pill.
    const noCover = panel.locator('.mp-scrape-badge[data-status="no-cover"]');
    await revealInScrapeList(panel, noCover);
    await expect(noCover).toBeVisible();
    await expect(noCover).toHaveText("无官方封面");
    expect(await noCover.locator("svg").count()).toBe(1);

    await panel.getByRole("button", { name: "关闭", exact: true }).click();
    await expect(panel).toHaveCount(0);
    expect(runtimeErrors).toEqual([]);
  });

  test(`h0_hb floating layers clear the banner at ${width}`, async ({ page }) => {
    await openLibrary(page, width);
    await importSeeds(page, width);
    const toast = page.locator(".mp-toast");
    await expect(toast).toBeVisible();

    await openSeededWork(page);
    const banner = page.locator(".mp-work-heading .mp-scrape-incomplete");
    await expect(banner).toBeVisible();
    const ball = page.locator(".mp-bubble-ball");
    await expect(ball).toBeVisible();

    const toastBox = (await toast.boundingBox())!;
    const bannerBox = (await banner.boundingBox())!;
    const ballBox = (await ball.boundingBox())!;
    // L08: neither the toast nor the ball covers the write-failure banner (and
    // its 放弃 button), and the toast clears the ball.
    expect(overlaps(toastBox, bannerBox)).toBe(false);
    expect(overlaps(bannerBox, ballBox)).toBe(false);
    expect(overlaps(toastBox, ballBox)).toBe(false);

    // L08: an open menu hides the transient toast instead of overlapping it.
    await page.getByRole("button", { name: "更多", exact: true }).click();
    await expect(page.locator(".mp-drive-menu")).toBeVisible();
    await expect(toast).toBeHidden();
    await page.keyboard.press("Escape");
  });

  test(`h0_hb collections labels and new-collection entry at ${width}`, async ({ page }) => {
    await page.setViewportSize({ width, height: width === 980 ? 720 : 900 });
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/?scenario=col3-cinema&chrome=hidden&delayMs=0&driveTest=1", { timeout: 15_000 });
    await page.getByRole("button", { name: "使用 Google 登录" }).click();
    await page.getByRole("button", { name: "影库", exact: true }).click();
    await page.getByRole("button", { name: "片单", exact: true }).click();
    const stage = page.locator(".mp-cinema-stage");

    // L13: tab 片单, eyebrow 我的片单, H1 全部片单 — three distinct labels.
    await expect(stage.getByRole("heading", { name: "全部片单", exact: true, level: 2 })).toBeVisible();
    await expect(stage.getByRole("button", { name: "我的片单", exact: true })).toBeVisible();

    // L13: 新建片单 is labelled and stays reachable with the tree collapsed (980).
    const newButton = page.getByRole("button", { name: "新建片单", exact: true }).first();
    await expect(newButton).toBeVisible();
    await newButton.click();
    await expect(page.getByRole("textbox", { name: "片单名称" })).toBeVisible();
    await page.getByRole("textbox", { name: "片单名称" }).press("Escape");
    // The compact window opened the tree as a drawer; its scrim dismisses it
    // before the overview cards can be clicked again.
    if (width <= 1024) {
      await page.locator(".mp-collection-drawer-scrim").click();
      await expect(page.getByRole("region", { name: "片单树" })).toHaveCount(0);
    }

    // L15: adding items to a 片单 says 加入片单…, not the library's 导入….
    await stage.getByRole("button", { name: /^私人影库/ }).dblclick();
    const importTrigger = page.locator(".mp-collection-import-trigger");
    await expect(importTrigger).toBeVisible();
    await expect(importTrigger).toHaveText(/加入片单…/);
  });

  test(`h0_hb thin-glass work links use the primary ink at ${width}`, async ({ page }) => {
    await openLibrary(page, width);
    await importSeeds(page, width);
    await openSeededWork(page);

    // L20: transparency 100 sets data-glass-thin; the metadata links then swap
    // the accent hue for the primary ink plus an underline.
    await page.evaluate(() => document.documentElement.setAttribute("data-glass-thin", "true"));
    const link = page.locator(".mp-lib-meta-link").first();
    await expect(link).toBeVisible();
    const styles = await link.evaluate((element) => {
      const probe = document.createElement("span");
      probe.style.color = "var(--color-ink-primary)";
      document.body.appendChild(probe);
      const ink = getComputedStyle(probe).color;
      probe.remove();
      const style = getComputedStyle(element);
      return { ink, color: style.color, decoration: style.textDecorationLine };
    });
    expect(styles.color).toBe(styles.ink);
    expect(styles.decoration).toBe("underline");
    const label = page.locator(".mp-lib-meta dt").first();
    const labelColor = await label.evaluate((element) => getComputedStyle(element).color);
    expect(labelColor).toBe(styles.ink);
  });
}
