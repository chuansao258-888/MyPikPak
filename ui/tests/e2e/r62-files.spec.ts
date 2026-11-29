import { expect, test, type Page } from "@playwright/test";
import { mkdirSync } from "node:fs";
import path from "node:path";

const SHOTS = "C:/Users/guany/Desktop/MyPikPak/.local/executor-logs/r62-shots";
const FOLDER_ID = "large-item-7";

async function signIn(page: Page, scenario: string, reducedMotion = false) {
  await page.setViewportSize({ width: 1440, height: 900 });
  if (reducedMotion) await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto(`/?scenario=${scenario}&chrome=hidden&delayMs=0`);
  await page.getByRole("button", { name: "发起授权登录" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
}

const list = (page: Page) => page.getByRole("listbox", { name: "文件与文件夹列表" });
const options = (page: Page) => list(page).getByRole("option");

async function asTextSelectionEmpty(page: Page) {
  expect(await page.evaluate(() => window.getSelection()?.toString() ?? "")).toBe("");
}

/** BRW-B14: the pointer path must work on the rendered tree, not only in the reducer. */
for (const surface of [
  { name: "folder", at: "large-folder", use: async (page: Page) => { await page.locator(`[data-entry-id="${FOLDER_ID}"]`).dblclick(); await expect(page.getByText("子目录文件-01.txt")).toBeVisible(); } },
  { name: "Recent", at: "m7a", use: async (page: Page) => { await page.getByRole("navigation", { name: "主导航" }).getByRole("button", { name: "最近添加" }).click(); await expect(page.getByRole("heading", { name: "最近添加" })).toBeVisible(); } },
] as const) {
  test(`BRW-B14 ctrl+click and shift+click select on cards and rows in ${surface.name}`, async ({ page }) => {
    await signIn(page, surface.at);
    await surface.use(page);
    for (const mode of ["grid", "list"] as const) {
      await page.getByRole("button", { name: mode === "grid" ? "网格视图" : "列表视图" }).click();
      await expect(options(page).first()).toBeVisible();
      await options(page).nth(0).click();
      await options(page).nth(2).click({ modifiers: ["Control"] });
      await expect(options(page).nth(0)).toHaveAttribute("aria-selected", "true");
      await expect(options(page).nth(2)).toHaveAttribute("aria-selected", "true");
      await expect(options(page).nth(1)).toHaveAttribute("aria-selected", "false");
      await expect(options(page).nth(4)).toHaveAttribute("aria-selected", "false");
      // Shift replaces with the display-order range from the anchor (index 2).
      await options(page).nth(4).click({ modifiers: ["Shift"] });
      await expect(options(page).nth(2)).toHaveAttribute("aria-selected", "true");
      await expect(options(page).nth(3)).toHaveAttribute("aria-selected", "true");
      await expect(options(page).nth(4)).toHaveAttribute("aria-selected", "true");
      await expect(options(page).nth(0)).toHaveAttribute("aria-selected", "false");
      await asTextSelectionEmpty(page);
      // A range click never opens an item.
      await expect(page.getByRole("dialog")).toHaveCount(0);
    }
  });
}

test("BRW-B14 ctrl+click and shift+click select in search results without text selection", async ({ page }) => {
  await signIn(page, "m7a");
  const search = page.getByRole("textbox", { name: "搜索云盘文件、文件夹" });
  await search.fill("mp4");
  await search.press("Enter");
  await expect(options(page).first()).toBeVisible();
  await page.waitForTimeout(400);
  const hits = await options(page).count();
  expect(hits).toBeGreaterThan(1);
  await options(page).nth(0).click();
  await options(page).nth(1).click({ modifiers: ["Control"] });
  await expect(options(page).nth(0)).toHaveAttribute("aria-selected", "true");
  await expect(options(page).nth(1)).toHaveAttribute("aria-selected", "true");
  await options(page).nth(2).click({ modifiers: ["Shift"] });
  await expect(options(page).nth(2)).toHaveAttribute("aria-selected", "true");
  await asTextSelectionEmpty(page);
});

test("BRW-B15 Recent → Files → Recent paints rows within 100 ms with no loading state and restored scroll", async ({ page }) => {
  await signIn(page, "m7a");
  const nav = page.getByRole("navigation", { name: "主导航" });
  const scroll = page.getByTestId("content-scroll");
  await nav.getByRole("button", { name: "最近添加" }).click();
  await expect(page.getByRole("heading", { name: "最近添加" })).toBeVisible();
  await scroll.evaluate((node) => { node.scrollTop = 420; node.dispatchEvent(new Event("scroll")); });
  await expect.poll(() => scroll.evaluate((node) => node.scrollTop)).toBeGreaterThan(300);

  await nav.getByRole("button", { name: "全部文件" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();

  const paint = await page.evaluate(() => new Promise<{ ms: number; rows: number; loading: boolean }>((resolve) => {
    const start = performance.now();
    const button = Array.from(document.querySelectorAll("nav button")).find((node) => node.textContent?.includes("最近添加")) as HTMLButtonElement;
    button.click();
    const sample = () => {
      const title = document.querySelector<HTMLElement>(".mp-page-title")?.textContent;
      const rows = document.querySelectorAll('[role="option"]').length;
      const loading = document.body.textContent?.includes("正在读取") ?? false;
      if (title === "最近添加" && rows > 0) resolve({ ms: performance.now() - start, rows, loading });
      else if (performance.now() - start > 3000) resolve({ ms: -1, rows, loading });
      else requestAnimationFrame(sample);
    };
    requestAnimationFrame(sample);
  }));
  expect(paint.ms).toBeGreaterThanOrEqual(0);
  expect(paint.ms).toBeLessThan(100);
  expect(paint.loading).toBe(false);
  await expect(scroll).toHaveJSProperty("scrollTop", 420);
});

test("UI-R62 A the title row stays pinned under the toolbar and its back button keeps working", async ({ page }) => {
  await signIn(page, "large-folder");
  await page.locator(`[data-entry-id="${FOLDER_ID}"]`).dblclick();
  await page.getByRole("button", { name: "列表视图" }).click();
  await expect(page.getByText("子目录文件-01.txt")).toBeVisible();
  const scroll = page.getByTestId("content-scroll");
  const row = page.locator(".mp-content-title-row--pinned");
  const before = await row.evaluate((node) => node.getBoundingClientRect().top);
  await scroll.evaluate((node) => { node.scrollTop = 600; node.dispatchEvent(new Event("scroll")); });
  await expect.poll(() => scroll.evaluate((node) => node.scrollTop)).toBeGreaterThan(450);

  const after = await page.evaluate(() => {
    const node = document.querySelector<HTMLElement>(".mp-content-title-row--pinned")!;
    const toolbar = document.querySelector<HTMLElement>(".mp-toolbar")!;
    const edge = document.querySelector<HTMLElement>(".mp-scroll-edge")!;
    return {
      rowTop: node.getBoundingClientRect().top,
      rowBottom: node.getBoundingClientRect().bottom,
      toolbarBottom: toolbar.getBoundingClientRect().bottom,
      edgeTop: edge.getBoundingClientRect().top,
      edgeZ: Number(getComputedStyle(edge).zIndex),
      rowZ: Number(getComputedStyle(node).zIndex),
    };
  });
  expect(after.rowTop).toBeCloseTo(after.toolbarBottom, 0);
  expect(after.rowTop).toBeLessThanOrEqual(before + 1);
  // R62-A2: the scroll-edge blur starts at the pinned row's lower edge and
  // extends downward; it never overlaps the row.
  expect(after.edgeTop).toBeGreaterThanOrEqual(after.rowBottom - 0.5);
  expect(after.edgeTop).toBeLessThanOrEqual(after.rowBottom + 1);
  expect(after.edgeZ).toBeLessThan(after.rowZ + 1);
  expect(after.rowZ).toBe(3);

  // A second scroll offset keeps the same viewport top: the row is pinned, not tracking.
  await scroll.evaluate((node) => { node.scrollTop = 260; node.dispatchEvent(new Event("scroll")); });
  await expect.poll(() => scroll.evaluate((node) => node.scrollTop)).toBe(260);
  expect(await row.evaluate((node) => node.getBoundingClientRect().top)).toBeCloseTo(after.rowTop, 0);

  // The pinned row paints above the scrolled content, so its back button stays clickable.
  const back = page.getByRole("button", { name: "返回上一级" });
  await expect(back).toBeVisible();
  await back.click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
});

test("UI-R62 A1 pinned row children are not masked or blurred", async ({ page }) => {
  await signIn(page, "large-folder");
  await page.locator(`[data-entry-id="${FOLDER_ID}"]`).dblclick();
  await page.getByRole("button", { name: "列表视图" }).click();
  await expect(page.getByText("子目录文件-01.txt")).toBeVisible();
  const scroll = page.getByTestId("content-scroll");
  await scroll.evaluate((node) => { node.scrollTop = 600; node.dispatchEvent(new Event("scroll")); });
  await expect.poll(() => scroll.evaluate((node) => node.scrollTop)).toBeGreaterThan(450);

  const probe = await page.evaluate(() => {
    const row = document.querySelector<HTMLElement>(".mp-content-title-row--pinned")!;
    const rowStyle = getComputedStyle(row);
    const centre = (el: Element) => { const r = el.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; };
    const offenders: string[] = [];
    for (const control of [row.querySelector(".mp-page-title")!, row.querySelector(".mp-view-toggle")!]) {
      const { x, y } = centre(control);
      for (const el of document.elementsFromPoint(x, y)) {
        const s = getComputedStyle(el);
        if (s.backdropFilter !== "none" || s.maskImage !== "none" || s.webkitMaskImage !== "none") {
          offenders.push(`${el instanceof HTMLElement ? el.className || el.tagName : el.tagName}: bf=${s.backdropFilter} mask=${s.maskImage}`);
        }
      }
    }
    const layer = getComputedStyle(row, "::before");
    return {
      rowMask: rowStyle.maskImage,
      rowBackdrop: rowStyle.backdropFilter,
      offenders,
      layerBackdrop: layer.backdropFilter,
      layerMask: layer.maskImage,
    };
  });
  // R62-A1: the row element itself no longer masks or filters its children.
  expect(probe.rowMask).toBe("none");
  expect(probe.rowBackdrop).toBe("none");
  // R62-A3: no hit-tested element over the title or the view toggle blurs or masks it
  // (the row's own background layer is a pseudo-element, so it cannot appear here).
  expect(probe.offenders).toEqual([]);
  // The glass, its blur and the dissolve stay on the row's background layer.
  expect(probe.layerBackdrop).not.toBe("none");
  expect(probe.layerMask).not.toBe("none");
});

type Frame = { transform: string; opacity: string };

async function watchListAnimations(page: Page, trigger: () => Promise<void>) {
  await page.evaluate(() => {
    const w = window as unknown as { __r62: Frame[]; __r62End: number };
    w.__r62 = [];
    w.__r62End = performance.now() + 900;
    const tick = () => {
      const el = document.querySelector<HTMLElement>(".mp-file-region");
      if (el) {
        const styles = getComputedStyle(el);
        for (const animation of el.getAnimations()) {
          const frames = (animation.effect as KeyframeEffect | null)?.getKeyframes?.() ?? [];
          w.__r62.push({
            transform: frames.map((frame) => (frame as Keyframe).transform ?? "").filter(Boolean).join(">") + "|" + styles.transform,
            opacity: frames.map((frame) => String((frame as Keyframe).opacity ?? "")).filter(Boolean).join(">") + "|" + styles.opacity,
          });
        }
      }
      if (performance.now() < w.__r62End) requestAnimationFrame(tick);
    };
    requestAnimationFrame(tick);
  });
  await trigger();
  await page.waitForTimeout(950);
  return page.evaluate(() => (window as unknown as { __r62: Frame[] }).__r62);
}

test("UI-R62 B folder navigation slides the incoming list in, reversed on back", async ({ page }) => {
  await signIn(page, "large-folder");
  const frames = await watchListAnimations(page, async () => {
    await page.locator(`[data-entry-id="${FOLDER_ID}"]`).dblclick();
  });
  // Amended UI-R62 B: no outgoing phase — entering runs only the incoming slide from +X to 0.
  const incoming = frames.filter((frame) => /matrix\(1, 0, 0, 1, (1[0-5]|\d)(\.\d*)?, 0\)/.test(frame.transform));
  expect(incoming.length).toBeGreaterThan(0);
  await expect(page.getByRole("heading", { name: "合成目录-0008" })).toBeVisible();

  const backFrames = await watchListAnimations(page, async () => {
    await page.getByRole("button", { name: "返回上一级" }).click();
  });
  expect(backFrames.filter((frame) => /matrix\(1, 0, 0, 1, -\d/.test(frame.transform)).length).toBeGreaterThan(0);
});

test("UI-R62 B a facet switch and a silent refresh are not folder navigation", async ({ page }) => {
  await signIn(page, "m7a");
  await page.getByRole("option", { name: /旅行照片/ }).dblclick();
  await expect(page.getByRole("heading", { name: "旅行照片" })).toBeVisible();
  await page.waitForTimeout(400);
  const frames = await watchListAnimations(page, async () => {
    await page.getByRole("navigation", { name: "主导航" }).getByRole("button", { name: "最近添加" }).click();
  });
  expect(frames.filter((frame) => !frame.transform.endsWith("|none") && !frame.transform.endsWith("|matrix(1, 0, 0, 1, 0, 0)")).length).toBe(0);
});

test("UI-R62 B reduced motion keeps the navigation to opacity only", async ({ page }) => {
  await signIn(page, "large-folder", true);
  const frames = await watchListAnimations(page, async () => {
    await page.locator(`[data-entry-id="${FOLDER_ID}"]`).dblclick();
  });
  expect(frames.length).toBeGreaterThan(0);
  expect(frames.every((frame) => frame.transform.endsWith("|matrix(1, 0, 0, 1, 0, 0)") || frame.transform.endsWith("|none"))).toBe(true);
});

test("UI-R62 evidence screenshots", async ({ page }) => {
  mkdirSync(SHOTS, { recursive: true });
  for (const width of [1440, 980]) {
    await signIn(page, "large-folder");
    await page.setViewportSize({ width, height: 900 });
    await page.locator(`[data-entry-id="${FOLDER_ID}"]`).dblclick();
    await page.getByRole("button", { name: "列表视图" }).click();
    await expect(page.getByText("子目录文件-01.txt")).toBeVisible();
    await page.getByTestId("content-scroll").evaluate((node) => { node.scrollTop = 600; node.dispatchEvent(new Event("scroll")); });
    await page.waitForTimeout(120);
    await page.screenshot({ path: path.join(SHOTS, `folder-scrolled-600-${width}.png`) });

    await signIn(page, "m7a");
    const nav = page.getByRole("navigation", { name: "主导航" });
    await page.setViewportSize({ width, height: 900 });
    await nav.getByRole("button", { name: "最近添加" }).click();
    await expect(page.getByRole("heading", { name: "最近添加" })).toBeVisible();
    await page.getByTestId("content-scroll").evaluate((node) => { node.scrollTop = 420; node.dispatchEvent(new Event("scroll")); });
    await nav.getByRole("button", { name: "全部文件" }).click();
    await nav.getByRole("button", { name: "最近添加" }).click();
    await page.waitForTimeout(150);
    await page.screenshot({ path: path.join(SHOTS, `recent-reentry-${width}.png`) });
  }
});
