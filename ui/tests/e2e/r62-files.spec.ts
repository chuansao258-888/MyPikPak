import { expect, test, type Page } from "@playwright/test";
import { mkdirSync } from "node:fs";
import path from "node:path";

const SHOTS = "C:/Users/guany/Desktop/MyPikPak/.local/executor-logs/r62-shots";
const FOLDER_ID = "large-item-7";

async function signIn(page: Page, scenario: string, reducedMotion = false, width = 1440) {
  await page.setViewportSize({ width, height: 900 });
  if (reducedMotion) await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto(`/?scenario=${scenario}&chrome=hidden&delayMs=0`);
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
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

  // Best of three: one wall-clock sample on a shared CI runner measures the runner.
  // Loading state and scroll position must hold on every revisit.
  const paints: number[] = [];
  for (let round = 0; round < 3; round += 1) {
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
    expect(paint.loading).toBe(false);
    await expect(scroll).toHaveJSProperty("scrollTop", 420);
    paints.push(paint.ms);
  }
  expect(Math.min(...paints), `revisit paints: ${paints.join(", ")} ms`).toBeLessThan(100);
});

/** UI-R62 A8: the pinned title row's box at scrollTop 0, measured on the base branch (b6efd93) at 900px height. */
const ROW_BOX_AT_TOP = {
  1440: { top: 77, bottom: 113, left: 266, right: 1406 },
  980: { top: 84, bottom: 120, left: 64, right: 976 },
} as const;

async function openSubfolder(page: Page) {
  await page.locator(`[data-entry-id="${FOLDER_ID}"]`).dblclick();
  await expect(page.getByText("子目录文件-01.txt")).toBeVisible();
}

async function scrollList(page: Page, top: number) {
  const scroll = page.getByTestId("content-scroll");
  // A folder that is still receiving pages re-applies its remembered scrollTop (BRW-B15), so keep
  // asking for the offset until it holds, the way a wheel would.
  await expect.poll(async () => {
    await scroll.evaluate((node, value) => {
      node.scrollTop = value;
      node.dispatchEvent(new Event("scroll"));
    }, top);
    return scroll.evaluate((node) => node.scrollTop);
  }).toBeGreaterThanOrEqual(Math.min(top, 400));
}

test("UI-R62 A8 title row sits outside the scroller at the same y", async ({ page }) => {
  for (const width of [1440, 980] as const) {
    const expected = ROW_BOX_AT_TOP[width];
    await signIn(page, "large-folder", false, width);
    await openSubfolder(page);
    const row = page.getByTestId("pinned-title-row");
    await expect(row).toHaveCount(1);
    // R62-A8: the row is not a descendant of the scroller at all.
    expect(await row.evaluate((node) => node.closest(".mp-content-scroll") !== null)).toBe(false);

    const box = (node: Element) => {
      const r = node.getBoundingClientRect();
      return { top: r.top, bottom: r.bottom, left: r.left, right: r.right };
    };
    const before = await row.evaluate(box);
    for (const key of ["top", "bottom", "left", "right"] as const) {
      expect(Math.abs(before[key] - expected[key]), `${width} row ${key} at scrollTop 0`).toBeLessThanOrEqual(1);
    }

    await scrollList(page, 600);
    const after = await row.evaluate(box);
    for (const key of ["top", "bottom", "left", "right"] as const) {
      expect(Math.abs(after[key] - expected[key]), `${width} row ${key} after scrolling`).toBeLessThanOrEqual(1);
    }

    // The row is fixed, so its back button keeps working while the list is scrolled.
    const back = page.getByRole("button", { name: "返回上一级" });
    await expect(back).toBeVisible();
    await back.click();
    await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
  }
});

test("UI-R62 A8 list is clipped at the row bottom", async ({ page }) => {
  await signIn(page, "large-folder");
  await openSubfolder(page);
  await scrollList(page, 140);
  const probe = await page.evaluate(() => {
    const row = document.querySelector<HTMLElement>("[data-testid='pinned-title-row']")!;
    const scroller = document.querySelector<HTMLElement>(".mp-content-scroll")!;
    const toolbar = document.querySelector<HTMLElement>(".mp-toolbar")!;
    const rowBox = row.getBoundingClientRect();
    const scrollBox = scroller.getBoundingClientRect();
    const bandY = (toolbar.getBoundingClientRect().bottom + rowBox.bottom) / 2;
    const straddling = Array.from(document.querySelectorAll<HTMLElement>("[role='option']")).find((card) => {
      const b = card.getBoundingClientRect();
      return b.width > 0 && b.top < bandY && b.bottom > bandY;
    });
    const bandX = straddling ? straddling.getBoundingClientRect().left + straddling.getBoundingClientRect().width / 2 : 0;
    return {
      rowBottom: rowBox.bottom,
      scrollerTop: scrollBox.top,
      hasStraddlingCard: Boolean(straddling),
      bandY,
      bandX,
      optionsAtBand: straddling
        ? document.elementsFromPoint(bandX, bandY).filter((node) => node.getAttribute("role") === "option").length
        : -1,
    };
  });
  // The scroller's clipped top edge is the row's lower edge.
  expect(Math.abs(probe.scrollerTop - probe.rowBottom)).toBeLessThanOrEqual(1);
  // A card that would cover the band is clipped away: nothing of the list is hit there.
  expect(probe.hasStraddlingCard).toBe(true);
  expect(probe.optionsAtBand).toBe(0);
});

test("UI-R62 A9 no edge effect on pinned pages", async ({ page }) => {
  await signIn(page, "large-folder");
  await openSubfolder(page);
  await scrollList(page, 600);
  const probe = await page.evaluate(() => {
    const row = document.querySelector<HTMLElement>("[data-testid='pinned-title-row']")!;
    const scroller = document.querySelector<HTMLElement>(".mp-content-scroll")!;
    const toolbar = document.querySelector<HTMLElement>(".mp-toolbar")!;
    const edge = document.querySelector<HTMLElement>("[data-testid='scroll-edge']");
    const edgeStyle = edge ? getComputedStyle(edge) : null;
    const offenders: string[] = [];
    const describe = (node: Element, style: CSSStyleDeclaration) =>
      `${node.tagName}.${(node as HTMLElement).className || "(no class)"}: bf=${style.backdropFilter} mask=${style.maskImage}`;
    for (const control of [row.querySelector<HTMLElement>(".mp-page-title")!, row.querySelector<HTMLElement>(".mp-view-toggle")!]) {
      for (let node: Element | null = control; node; node = node.parentElement) {
        const style = getComputedStyle(node);
        if (style.backdropFilter !== "none" || style.maskImage !== "none" || style.webkitMaskImage !== "none") {
          offenders.push(describe(node, style));
        }
      }
    }
    // Nothing is painted between the toolbar and the list either.
    const bandY = (toolbar.getBoundingClientRect().bottom + row.getBoundingClientRect().bottom) / 2;
    const bandX = row.getBoundingClientRect().left + row.getBoundingClientRect().width / 2;
    for (const node of document.elementsFromPoint(bandX, bandY)) {
      const style = getComputedStyle(node);
      if (style.backdropFilter !== "none" || style.maskImage !== "none" || style.webkitMaskImage !== "none") {
        offenders.push(`band:${describe(node, style)}`);
      }
    }
    const rowStyle = getComputedStyle(row);
    return {
      edgePresent: Boolean(edge),
      edgeDisplay: edgeStyle?.display ?? null,
      edgeOpacity: edgeStyle?.opacity ?? null,
      scrollerBorderTop: getComputedStyle(scroller).borderTopWidth,
      rowBackground: rowStyle.backgroundColor,
      rowBackdrop: rowStyle.backdropFilter,
      rowMask: rowStyle.maskImage,
      offenders,
    };
  });
  const edgeHidden = !probe.edgePresent || probe.edgeDisplay === "none" || probe.edgeOpacity === "0";
  expect(edgeHidden).toBe(true);
  expect(probe.rowBackground).toBe("rgba(0, 0, 0, 0)");
  expect(probe.rowBackdrop).toBe("none");
  expect(probe.rowMask).toBe("none");
  expect(probe.scrollerBorderTop).toBe("0px");
  expect(probe.offenders).toEqual([]);
});

test("UI-R62 A10 other pages keep the toolbar edge", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 260 });
  await page.goto("/?scenario=ui-active-transfers&chrome=hidden&delayMs=0");
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await page.getByRole("navigation", { name: "主导航" }).getByRole("button", { name: /传输/ }).click();
  await expect(page.getByRole("heading", { name: "传输", exact: true })).toBeVisible();
  const scroll = page.getByTestId("content-scroll");
  await expect(scroll.evaluate((node) => node.scrollHeight - node.clientHeight)).resolves.toBeGreaterThan(0);
  await scroll.evaluate((node) => { node.scrollTop = node.scrollHeight; node.dispatchEvent(new Event("scroll")); });
  await expect.poll(() => scroll.evaluate((node) => node.scrollTop)).toBeGreaterThan(0);
  await expect(page.locator(".mp-scroll-edge--visible")).toHaveCount(1);
  // FX-04 fades in on a transition; wait for it to settle before reading its state.
  await expect(page.locator("[data-testid='scroll-edge']")).toHaveCSS("opacity", "1");
  const probe = await page.evaluate(() => {
    const edge = document.querySelector<HTMLElement>("[data-testid='scroll-edge']")!;
    const scroller = document.querySelector<HTMLElement>(".mp-content-scroll")!;
    const slot = document.querySelector<HTMLElement>("[data-testid='pinned-header-slot']")!;
    const box = edge.getBoundingClientRect();
    return {
      top: box.top,
      bottom: box.bottom,
      opacity: getComputedStyle(edge).opacity,
      scrollerTop: scroller.getBoundingClientRect().top,
      padTop: getComputedStyle(scroller).paddingTop,
      slotChildren: slot.childElementCount,
    };
  });
  expect(probe.slotChildren).toBe(0);
  expect(probe.scrollerTop).toBe(0);
  expect(probe.padTop).toBe("77px");
  expect(probe.opacity).toBe("1");
  // FX-04 stays where it was: the 24px band under the floating toolbar.
  expect(Math.abs(probe.top - 40)).toBeLessThanOrEqual(1);
  expect(Math.abs(probe.bottom - 64)).toBeLessThanOrEqual(1);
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
