import { expect, test, type Page } from "@playwright/test";

// R58-B live-app feedback: viewer nav/filmstrip, Files back button, folder details, layout flash,
// search results page. Preview scenarios only; headless. Reduced motion is exercised where relevant.

const VIEWER = "viewer-image-ok";

async function signInFiles(page: Page, scenario = "normal", reduce = true) {
  await page.setViewportSize({ width: 1440, height: 900 });
  if (reduce) await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto(`/?scenario=${scenario}&chrome=hidden&delayMs=0`);
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
}

async function openViewer(page: Page, scenario: string, width = 1440, height = 900) {
  await page.setViewportSize({ width, height });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto(`/?scenario=${scenario}&chrome=hidden&delayMs=0`);
}

test.describe("B1 — image viewer edge navigation", () => {
  test("UI-R65: 42px round glass prev/next, 16px inset, vertically centred, visible without hover; geometry matches the player stage edges", async ({ page }) => {
    await openViewer(page, VIEWER);
    await expect(page.getByText("4032 × 3024")).toBeVisible(); // landscape item loaded

    const stage = page.locator(".mp-viewer-stage");
    const stageBox = (await stage.boundingBox())!;
    const prev = page.getByRole("button", { name: "上一张" });
    const next = page.getByRole("button", { name: "下一张" });
    await expect(prev).toHaveCount(1);
    await expect(next).toHaveCount(1);

    const prevBox = (await prev.boundingBox())!;
    const nextBox = (await next.boundingBox())!;
    expect(Math.round(prevBox.width)).toBe(42);
    expect(Math.round(prevBox.height)).toBe(42);
    expect(Math.round(nextBox.width)).toBe(42);
    expect(Math.round(nextBox.height)).toBe(42);
    // 16px inset from the stage edges.
    expect(Math.abs(prevBox.x - (stageBox.x + 16))).toBeLessThanOrEqual(1);
    expect(Math.abs(nextBox.x + nextBox.width - (stageBox.x + stageBox.width - 16))).toBeLessThanOrEqual(1);
    // Vertically centred on the stage.
    expect(Math.abs(prevBox.y + prevBox.height / 2 - (stageBox.y + stageBox.height / 2))).toBeLessThanOrEqual(1);
    expect(Math.abs(nextBox.y + nextBox.height / 2 - (stageBox.y + stageBox.height / 2))).toBeLessThanOrEqual(1);
    // Chevron glyphs are 20px.
    const prevChevron = (await prev.locator("svg").boundingBox())!;
    expect(Math.round(prevChevron.width)).toBe(20);
    expect(Math.round(prevChevron.height)).toBe(20);

    // UI-R65: visible whenever available, without any pointer hovering.
    await expect(prev).toHaveCSS("opacity", "1");
    await expect(next).toHaveCSS("opacity", "1");

    // Same viewport: the player stage-edge buttons share the image viewer's geometry (the bottom
    // toolbar also has chevron buttons, so select the stage edges by their side-nav classes).
    await page.goto("/viewer.html?scenario=player-landscape-playing");
    await expect(page.getByRole("main", { name: "视频播放器" })).toBeVisible();
    const playerStage = page.locator(".mp-viewer-stage");
    // Pointer activity guarantees the chrome (and the stage edges) is shown.
    await playerStage.hover();
    const playerStageBox = (await playerStage.boundingBox())!;
    const playerPrev = page.locator(".mp-viewer-side-nav--prev");
    const playerNext = page.locator(".mp-viewer-side-nav--next");
    await expect(playerPrev).toHaveCount(1);
    await expect(playerNext).toHaveCount(1);
    await expect(playerPrev).toHaveCSS("opacity", "1");

    const playerPrevBox = (await playerPrev.boundingBox())!;
    const playerNextBox = (await playerNext.boundingBox())!;
    // Heights/widths identical to the image viewer.
    expect(Math.round(playerPrevBox.width)).toBe(Math.round(prevBox.width));
    expect(Math.round(playerPrevBox.height)).toBe(Math.round(prevBox.height));
    expect(Math.round(playerNextBox.width)).toBe(Math.round(nextBox.width));
    expect(Math.round(playerNextBox.height)).toBe(Math.round(nextBox.height));
    // Offsets from the stage edges identical (16px insets, vertically centred).
    expect(Math.abs(playerPrevBox.x - (playerStageBox.x + 16))).toBeLessThanOrEqual(1);
    expect(Math.abs(playerNextBox.x + playerNextBox.width - (playerStageBox.x + playerStageBox.width - 16))).toBeLessThanOrEqual(1);
    expect(Math.abs(playerPrevBox.y + playerPrevBox.height / 2 - (playerStageBox.y + playerStageBox.height / 2))).toBeLessThanOrEqual(1);
    expect(Math.abs(playerNextBox.y + playerNextBox.height / 2 - (playerStageBox.y + playerStageBox.height / 2))).toBeLessThanOrEqual(1);
    // Chevron geometry identical.
    const playerPrevChevron = (await playerPrev.locator("svg").boundingBox())!;
    expect(Math.round(playerPrevChevron.width)).toBe(Math.round(prevChevron.width));
    expect(Math.round(playerPrevChevron.height)).toBe(Math.round(prevChevron.height));
  });

  test("edge buttons step and hide at the boundaries", async ({ page }) => {
    await openViewer(page, VIEWER);
    await expect(page.getByText("4032 × 3024")).toBeVisible();
    const stage = page.locator(".mp-viewer-stage");
    await stage.hover();
    // viewer-image-ok starts at item 3 of 16; step to the last.
    for (let i = 0; i < 13; i += 1) {
      await page.getByRole("button", { name: "下一张" }).click();
    }
    await expect(page.getByText("16 / 16")).toBeVisible();
    await expect(page.getByRole("button", { name: "下一张" })).toHaveCount(0);
    await expect(page.getByRole("button", { name: "上一张" })).toHaveCount(1);
  });

  test("single-item viewer shows no edge buttons; last boundary hides only next", async ({ page }) => {
    await openViewer(page, "viewer-single");
    await expect(page.getByRole("button", { name: "上一张" })).toHaveCount(0);
    await expect(page.getByRole("button", { name: "下一张" })).toHaveCount(0);

    await openViewer(page, "viewer-boundary");
    await expect(page.getByRole("button", { name: "下一张" })).toHaveCount(0);
    await expect(page.getByRole("button", { name: "上一张" })).toHaveCount(1);
  });
});

test.describe("B2 — filmstrip horizontal scroll", () => {
  test("wheel scrolls horizontally, drag scrolls, click still selects, current stays in view", async ({ page }) => {
    await openViewer(page, VIEWER, 900, 700); // narrow enough that the windowed strip overflows
    await expect(page.getByText("4032 × 3024")).toBeVisible();

    const track = page.locator(".mp-viewer-filmstrip-items");
    const overflow = await track.evaluate((n) => ({ sw: n.scrollWidth, cw: n.clientWidth }));
    expect(overflow.sw).toBeGreaterThan(overflow.cw + 20);

    // Vertical wheel → horizontal scroll.
    await track.evaluate((n) => { n.scrollLeft = 0; });
    await track.hover();
    await page.mouse.wheel(0, 180);
    await expect.poll(() => track.evaluate((n) => n.scrollLeft)).toBeGreaterThan(0);

    // Pointer drag scrolls past the 4px threshold.
    await track.evaluate((n) => { n.scrollLeft = 0; });
    const box = (await track.boundingBox())!;
    await page.mouse.move(box.x + box.width - 20, box.y + box.height / 2);
    await page.mouse.down();
    await page.mouse.move(box.x + 20, box.y + box.height / 2, { steps: 8 });
    await page.mouse.up();
    await expect.poll(() => track.evaluate((n) => n.scrollLeft)).toBeGreaterThan(0);

    // The current thumbnail is kept scrolled into view.
    const trackBox = (await track.boundingBox())!;
    const activeBox = (await page.locator('[data-film-current="true"]').boundingBox())!;
    expect(activeBox.x).toBeGreaterThanOrEqual(trackBox.x - 1);
    expect(activeBox.x + activeBox.width).toBeLessThanOrEqual(trackBox.x + trackBox.width + 1);
  });

  test("a plain click on a thumbnail still selects (no drag)", async ({ page }) => {
    await openViewer(page, VIEWER, 900, 700);
    await expect(page.getByText("4032 × 3024")).toBeVisible();
    // viewer-image-ok starts at item 3; clicking the first thumbnail selects item 1.
    await page.getByRole("listitem").first().click();
    await expect(page.getByText("1 / 16")).toBeVisible();
    await expect(page.getByRole("listitem").first()).toHaveAttribute("aria-current", "true");
  });
});

test.describe("B3 — Files 返回上一级 in the title row (R59-C)", () => {
  test("hidden at root and in facets; inside a folder a 32px button sits left of the title, centred with it; click returns to parent", async ({ page }) => {
    await signInFiles(page, "normal");

    // At the root there is no back button.
    const back = page.getByRole("button", { name: "返回上一级" });
    await expect(back).toHaveCount(0);

    await page.getByRole("option", { name: /旅行照片/ }).dblclick();
    const title = page.getByRole("heading", { name: "旅行照片" });
    await expect(title).toBeVisible();
    await expect(back).toBeVisible();

    const bb = (await back.boundingBox())!;
    const tb = (await title.boundingBox())!;
    expect(Math.round(bb.width)).toBe(32);
    expect(Math.round(bb.height)).toBe(32);
    // Start of the title row: left of the folder title.
    expect(bb.x + bb.width).toBeLessThanOrEqual(tb.x + 1);
    // Vertically centred with the title.
    expect(Math.abs((bb.y + bb.height / 2) - (tb.y + tb.height / 2))).toBeLessThanOrEqual(2);

    // Click navigates to the parent, exactly like the breadcrumb parent.
    await back.click();
    await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
    await expect(back).toHaveCount(0);
  });

  test("hidden inside the 已加星标 facet", async ({ page }) => {
    await signInFiles(page, "m7a");
    await page.getByRole("button", { name: /已加星标/ }).click();
    await expect(page.getByRole("heading", { name: "已加星标" })).toBeVisible();
    await expect(page.getByRole("button", { name: "返回上一级" })).toHaveCount(0);
  });
});

test.describe("B5 — details-close layout flash", () => {
  test("content width never changes across the details dialog close (sampled every frame)", async ({ page }) => {
    await page.setViewportSize({ width: 1440, height: 900 });
    await page.goto("/?scenario=m4-writes&chrome=hidden&delayMs=0");
    await page.getByRole("button", { name: "使用 Google 登录" }).click();
    await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();

    await page.getByRole("option").first().press("Shift+F10");
    await page.getByRole("menuitem", { name: "详细信息" }).click();
    const dialog = page.locator("dialog[data-dialog='file-detail']");
    await expect(dialog).toBeVisible();

    const widthBefore = await page.locator(".mp-content-scroll").evaluate((n) => n.getBoundingClientRect().width);
    const samples = await page.evaluate(async () => {
      const el = document.querySelector(".mp-content-scroll")!;
      const closeBtn = document.querySelector("dialog[data-dialog='file-detail'] .mp-detail-close") as HTMLButtonElement | null;
      const out: number[] = [];
      let stop = false;
      const record = () => {
        out.push(el.getBoundingClientRect().width);
        if (!stop) requestAnimationFrame(record);
      };
      requestAnimationFrame(record);
      await new Promise((r) => requestAnimationFrame(r));
      closeBtn?.click();
      await new Promise((r) => setTimeout(r, 500));
      stop = true;
      return out;
    });

    await expect(dialog).toBeHidden();
    expect(samples.length).toBeGreaterThan(10);
    const spread = Math.max(...samples) - Math.min(...samples);
    expect(spread).toBeLessThan(1);
    expect(Math.abs(samples[0]! - widthBefore)).toBeLessThan(1);
  });
});

test.describe("B6 — search results page", () => {
  const field = (page: Page) => page.getByRole("textbox", { name: "搜索云盘文件、文件夹" });

  async function runSearch(page: Page, keyword: string) {
    await field(page).fill(keyword);
    await page.keyboard.press("Enter");
    await expect(page.getByRole("heading", { name: `“${keyword}” 的搜索结果` })).toBeVisible();
  }

  test("B6a: a complete local query drops the empty results-meta slot and sits the chips at normal spacing", async ({ page }) => {
    await signInFiles(page, "m7a");
    await runSearch(page, "海边");
    await expect(page.getByRole("option", { name: /海边日记/ })).toBeVisible();
    await expect(page.locator(".mp-search-results-meta")).toHaveCount(0);

    const gap = await page.evaluate(() => {
      // FB-1a removed the count line under page titles; measure from the title group instead.
      const title = document.querySelector(".mp-content-title-group");
      const chip = document.querySelector(".mp-search-results .mp-filter-chip");
      if (!title || !chip) return Number.NaN;
      return chip.getBoundingClientRect().top - title.getBoundingClientRect().bottom;
    });
    // Without the reserved 24px slot the chips sit within the normal header→content spacing.
    expect(gap).toBeGreaterThanOrEqual(0);
    expect(gap).toBeLessThanOrEqual(28);
  });

  test("B6b: image and video hits show thumbnails like the Files page", async ({ page }) => {
    await signInFiles(page, "m7a");
    await runSearch(page, "海岸日出");
    const card = page.getByRole("option", { name: /海岸日出/ });
    await expect(card).toBeVisible();
    await expect(card.locator("img.mp-file-card-thumb-img")).toHaveCount(1);

    await runSearch(page, "海边日记");
    const videoCard = page.getByRole("option", { name: /海边日记/ });
    await expect(videoCard.locator("img.mp-file-card-thumb-img")).toHaveCount(1);
  });
});

test.describe("E2 — one-band viewer bottom chrome", () => {
  test("single ≈112px band at 1440x900 with centred toolbar, right counter/toggle, no internal separator, collapses to ≈48px and recomputes fit", async ({ page }) => {
    await openViewer(page, VIEWER, 1440, 900);
    await expect(page.getByText("4032 × 3024")).toBeVisible();

    const band = page.locator(".mp-viewer-bottom-band");
    const toolbar = page.getByRole("toolbar", { name: "图片工具" });
    const counter = page.locator(".mp-viewer-bottom-counter");
    const stage = page.locator(".mp-viewer-stage");

    await expect(toolbar.getByRole("button", { name: "上一项" })).toHaveCount(0);
    await expect(toolbar.getByRole("button", { name: "下一项" })).toHaveCount(0);
    await expect(counter).toContainText("3 / 16");

    const bandBox = (await band.boundingBox())!;
    const toolbarBox = (await toolbar.boundingBox())!;
    const counterBox = (await counter.boundingBox())!;
    const stageBefore = (await stage.boundingBox())!;

    expect(bandBox.height).toBeGreaterThanOrEqual(108);
    expect(bandBox.height).toBeLessThanOrEqual(116);
    // Toolbar is horizontally centred inside the band.
    const bandCenter = bandBox.x + bandBox.width / 2;
    const toolbarCenter = toolbarBox.x + toolbarBox.width / 2;
    expect(Math.abs(toolbarCenter - bandCenter)).toBeLessThanOrEqual(2);
    // Counter/toggle sits at the band's right end.
    expect(bandBox.x + bandBox.width - (counterBox.x + counterBox.width)).toBeLessThanOrEqual(28);
    // No internal separator border on the toolbar.
    const toolbarBorderTop = await toolbar.evaluate((el) => getComputedStyle(el).borderTopWidth);
    expect(toolbarBorderTop).toBe("0px");

    const zoomBefore = await page.locator(".mp-viewer-zoom-label").innerText();
    await page.getByRole("button", { name: "收起缩略图" }).click();

    const collapsedBandBox = (await band.boundingBox())!;
    const stageAfter = (await stage.boundingBox())!;
    expect(collapsedBandBox.height).toBeGreaterThanOrEqual(44);
    expect(collapsedBandBox.height).toBeLessThanOrEqual(52);
    expect(stageAfter.height).toBeGreaterThan(stageBefore.height + 50);
    await expect.poll(() => page.locator(".mp-viewer-zoom-label").innerText()).not.toBe(zoomBefore);
  });
});
