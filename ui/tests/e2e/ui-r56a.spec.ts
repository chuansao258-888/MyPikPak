import { expect, test, type Locator, type Page } from "@playwright/test";
import { narrowBreadcrumbRow } from "./helpers/breadcrumb";

const LONG_FOLDER_NAME = "这是一个用于验证单行省略号和完整标题提示的超长文件夹名称并且继续延伸以确保页面标题也会按可用宽度正确截断";

async function signIn(page: Page, scenario: string, width = 980, height = 700) {
  await page.setViewportSize({ width, height });
  await page.goto(`/?scenario=${scenario}&chrome=hidden&delayMs=0`);
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
}

// LC-83: a one-line name is cut at the side only; `hidden` took the lower part of g, j, p and y.
async function expectEllipsis(target: Locator, title: string, overflow = "clip visible") {
  await expect(target).toHaveAttribute("title", title);
  const style = await target.evaluate((element) => {
    const computed = getComputedStyle(element);
    return {
      overflow: computed.overflow,
      textOverflow: computed.textOverflow,
      whiteSpace: computed.whiteSpace,
      clipped: element.scrollWidth > element.clientWidth,
    };
  });
  expect(style).toMatchObject({ overflow, textOverflow: "ellipsis", whiteSpace: "nowrap", clipped: true });
}

test("long folder names truncate with native tooltips in card, row, title, and breadcrumb", async ({ page }) => {
  await signIn(page, "large-folder", 700, 520);
  const cardName = page.locator(".mp-file-card-name", { hasText: LONG_FOLDER_NAME });
  await expectEllipsis(cardName, LONG_FOLDER_NAME);

  await page.getByRole("button", { name: "列表视图" }).click();
  const rowName = page.locator(".mp-file-row-name", { hasText: LONG_FOLDER_NAME });
  await expectEllipsis(rowName, LONG_FOLDER_NAME);
  await page.getByRole("option", { name: new RegExp(LONG_FOLDER_NAME) }).dblclick();

  const title = page.getByRole("heading", { name: LONG_FOLDER_NAME, exact: true });
  await expectEllipsis(title, LONG_FOLDER_NAME);
  const crumb = page.locator('.mp-crumb-current[aria-current="location"]');
  await expectEllipsis(crumb, LONG_FOLDER_NAME);
});

test("compact breadcrumb collapses middle ancestors into an ellipsis menu", async ({ page }) => {
  await signIn(page, "pagination", 980, 700);
  for (const name of [/2026 夏季归档/, /海岸与灯塔/, /精选原片/]) {
    await page.getByRole("option", { name }).dblclick();
  }
  await narrowBreadcrumbRow(page);
  const trigger = page.getByRole("button", { name: "展开上级目录" });
  await expect(trigger).toBeVisible();
  await expect(trigger.locator('[data-icon="ellipsis"]')).toBeVisible();
});

test("cloud textarea has no resize grip, uses the scrollbar of text fields, and grows only to six lines", async ({ page }) => {
  await signIn(page, "m5b", 1440, 900);
  await page.getByRole("button", { name: "云下载", exact: true }).click();
  const textarea = page.getByRole("dialog", { name: "粘贴链接或打开种子" }).getByRole("textbox");
  const initial = await textarea.evaluate((element) => ({
    height: element.getBoundingClientRect().height,
    resize: getComputedStyle(element).resize,
    // UI-19: with a standard scrollbar-width the browser would draw its own bar with arrows.
    scrollbarWidth: getComputedStyle(element).scrollbarWidth,
    track: getComputedStyle(element, "::-webkit-scrollbar").width,
  }));
  expect(initial.resize).toBe("none");
  expect(initial.scrollbarWidth).toBe("auto");
  expect(initial.track).toBe("8px");

  // The shared auto-grow hook starts at three lines. Cross that minimum.
  await textarea.fill("one\ntwo\nthree\nfour");
  // The auto-grow runs after the input commits, so poll the height instead of one synchronous read.
  await expect.poll(() => textarea.evaluate((element) => element.getBoundingClientRect().height)).toBeGreaterThan(initial.height);
  await textarea.fill(Array.from({ length: 10 }, (_, index) => `line-${index}`).join("\n"));
  const capped = await textarea.evaluate((element) => ({
    height: element.getBoundingClientRect().height,
    lineHeight: Number.parseFloat(getComputedStyle(element).lineHeight),
    padding: Number.parseFloat(getComputedStyle(element).paddingTop) + Number.parseFloat(getComputedStyle(element).paddingBottom),
    scrolls: element.scrollHeight > element.clientHeight,
  }));
  expect(capped.height).toBeLessThanOrEqual(capped.lineHeight * 6 + capped.padding + 2);
  expect(capped.scrolls).toBe(true);
});

// UI-R62 B (amended): folder navigation slides the incoming LIST REGION 16px, and reduced motion
// keeps it to opacity only. Sampled from before the click so the 220ms animation cannot be missed.
async function watchListRegionTransforms(page: Page, trigger: () => Promise<void>) {
  await page.evaluate(() => {
    const w = window as unknown as { __r56a: string[][]; __until: number };
    w.__r56a = [];
    w.__until = performance.now() + 900;
    const tick = () => {
      const region = document.querySelector<HTMLElement>(".mp-file-region");
      if (region) {
        const computed = getComputedStyle(region).transform;
        for (const animation of region.getAnimations()) {
          const frames = (animation.effect as KeyframeEffect | null)?.getKeyframes?.() ?? [];
          w.__r56a.push([...frames.map((frame) => String((frame as Keyframe).transform ?? "")), computed]);
        }
      }
      if (performance.now() < w.__until) requestAnimationFrame(tick);
    };
    requestAnimationFrame(tick);
  });
  await trigger();
  await page.waitForTimeout(950);
  return page.evaluate(() => (window as unknown as { __r56a: string[][] }).__r56a);
}

const slides16 = (values: string[]) => values.some((value) => value.includes("16px")
  || /^matrix\(1, 0, 0, 1, 1[0-6](\.\d+)?, 0\)$/.test(value));
const noTransform = (values: string[]) => values.every((value) => value === "" || value === "none"
  || value === "matrix(1, 0, 0, 1, 0, 0)");

for (const reducedMotion of [false, true]) {
  test(`folder navigation uses the directional transition${reducedMotion ? " with opacity only under reduced motion" : ""}`, async ({ page }) => {
    await page.emulateMedia({ reducedMotion: reducedMotion ? "reduce" : "no-preference" });
    await signIn(page, "pagination", 980, 700);
    const samples = await watchListRegionTransforms(page, async () => {
      await page.getByRole("option", { name: /旅行照片/ }).dblclick();
    });
    const frames = samples.flat();
    expect(frames.length).toBeGreaterThan(0);
    if (reducedMotion) {
      // R62-B reduced motion: the list region fades, it never translates.
      expect(frames.every((value) => noTransform([value]))).toBe(true);
      expect(await page.getByRole("heading", { name: "旅行照片", exact: true }).isVisible()).toBe(true);
    } else {
      expect(slides16(frames)).toBe(true);
    }
  });
}

test("breadcrumb back restores a long folder scroll position within two pixels", async ({ page }) => {
  await signIn(page, "large-folder", 1280, 360);
  const scroll = page.getByTestId("content-scroll");
  await scroll.evaluate((element) => { element.scrollTop = 4000; element.dispatchEvent(new Event("scroll")); });
  const folderId = await page.locator('[data-entry-id^="large-item-"]').evaluateAll((entries) => {
    const scrollRect = document.querySelector(".mp-content-scroll")?.getBoundingClientRect();
    const visible = entries.find((entry) => {
      const rect = entry.getBoundingClientRect();
      return entry.textContent?.includes("合成目录") && rect.bottom > (scrollRect?.top ?? 0) && rect.top < (scrollRect?.bottom ?? innerHeight);
    });
    return (visible as HTMLElement | undefined)?.dataset.entryId ?? "";
  });
  expect(folderId).not.toBe("");
  const folderCard = page.locator(`[data-entry-id="${folderId}"]`);
  await folderCard.scrollIntoViewIfNeeded();
  const before = await scroll.evaluate((element) => element.scrollTop);
  await folderCard.dblclick();
  await expect(page.getByText("子目录文件-01.txt", { exact: true })).toBeVisible();
  await page.getByRole("navigation", { name: "目录路径" }).getByRole("button", { name: "全部文件" }).click();
  await expect(page.locator(`[data-entry-id="${folderId}"]`)).toBeVisible();
  const restored = await scroll.evaluate((element) => element.scrollTop);
  expect(Math.abs(restored - before)).toBeLessThanOrEqual(2);
});

test("details actions use the info glyph in the selection bar and context menu", async ({ page }) => {
  await signIn(page, "m4-writes", 1440, 900);
  const entry = page.getByRole("option").first();
  await entry.click();
  const selectionDetails = page.getByRole("button", { name: "详细信息" });
  await expect(selectionDetails.locator('[data-icon="info"]')).toBeVisible();
  await entry.click({ button: "right" });
  const menuDetails = page.getByRole("menuitem", { name: "详细信息" });
  await expect(menuDetails.locator('[data-icon="info"]')).toBeVisible();
});

for (const [width, height] of [[1440, 900], [980, 700]] as const) {
  test(`sidebar and top bar are flush with window edges at ${width}px`, async ({ page }) => {
    await signIn(page, "m5b", width, height);
    const geometry = await page.evaluate(() => {
      const sidebar = document.querySelector<HTMLElement>(".mp-sidebar")!.getBoundingClientRect();
      const toolbar = document.querySelector<HTMLElement>(".mp-toolbar")!.getBoundingClientRect();
      const bubble = document.querySelector<HTMLElement>(".mp-bubble-ball")!.getBoundingClientRect();
      return { sidebar, toolbar, bubble, width: innerWidth, height: innerHeight };
    });
    expect(geometry.sidebar.left).toBe(0);
    expect(geometry.sidebar.top).toBe(0);
    expect(geometry.height - geometry.sidebar.bottom).toBe(0);
    expect(geometry.toolbar.top).toBe(0);
    expect(geometry.width - geometry.toolbar.right).toBe(0);
    expect(geometry.bubble.left).toBeGreaterThan(geometry.sidebar.right);
    expect(geometry.bubble.right).toBeLessThanOrEqual(geometry.width);
  });
}
