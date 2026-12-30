import { expect, test, type Page } from "@playwright/test";
import { applyAppearance, paintWallpaper } from "./helpers/appearance";
import { importDemoWorks, openNav, signInAt } from "./helpers/lc15-pages";

// LC-136: text on a dark wallpaper adopts the wall ink (R1), and dark card ink
// keeps >= 4.5:1 contrast with its light edge over dark regions (R2).

const DARK_WALL = [["#6d4531", "#2c2a29"], "rgba(255, 255, 255, 0.35)"] as const;

const OWNED_SURFACE_SELECTOR = [
  ".mp-glass-panel:not(.mp-collections-sidebar)",
  ".mp-list-panel",
  ".mp-card",
  ".mp-file-card",
  ".mp-duplicate-card",
  ".mp-notice-card",
  ".mp-share-table-wrap",
  ".mp-external-items",
  ".mp-selection-header",
  ".mp-collection-overview-card",
  ".mp-work-reels",
  ".mp-lib-tag",
  ".mp-scrape-incomplete",
  ".mp-scrape-dock",
  ".mp-field-shell",
  ".mp-glass-menu",
  ".mp-btn--primary",
  ".mp-btn--secondary",
  ".mp-btn--glass",
  ".mp-filter-chip",
  ".mp-segmented",
  ".mp-view-toggle",
  ".mp-select-trigger",
  ".mp-input",
  ".mp-search-field",
  ".mp-nav-badge",
  ".mp-bubble-ball",
  ".mp-bubble-panel",
  ".mp-toast",
  ".mp-selection-bar",
  ".mp-sidebar",
  ".mp-toolbar",
  ".mp-badge",
  ".mp-lib-studio-mark",
  ".mp-work-poster-badge",
  ".mp-work-code",
  ".mp-duplicate-reason",
  ".mp-sr-only",
  '[role="dialog"]',
  '[role="menu"]',
  '[role="tablist"] button[aria-selected="true"]',
].join(",");

async function findBareTextWithWrongInk(page: Page, pageLabel: string): Promise<string[]> {
  return page.evaluate(({ label, ownSelector }) => {
    const root = document.querySelector(".mp-main-col");
    if (!root) return [`${label}: missing .mp-main-col`];
    const isLightColor = (colour: string) => {
      const parts = colour.match(/[\d.]+/g)?.map((part) => Number(part) * (colour.startsWith("color(") ? 255 : 1));
      if (!parts || parts.length < 3) return true;
      const lum = [0.2126, 0.7152, 0.0722].reduce((sum, share, idx) => {
        const srgb = parts[idx]! / 255;
        return sum + share * (srgb <= 0.04045 ? srgb / 12.92 : ((srgb + 0.055) / 1.055) ** 2.4);
      }, 0);
      return lum >= 0.7;
    };
    const isVisible = (el: Element) => {
      const style = getComputedStyle(el);
      if (style.display === "none" || style.visibility === "hidden" || Number(style.opacity) === 0) return false;
      const rect = el.getBoundingClientRect();
      return rect.width > 1 && rect.height > 1 && rect.bottom > 0 && rect.top < innerHeight && rect.right > 0 && rect.left < innerWidth;
    };
    const bad: string[] = [];
    const seen = new Set<string>();
    const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
    while (walker.nextNode()) {
      const text = walker.currentNode.textContent?.trim() ?? "";
      if (!text) continue;
      const el = walker.currentNode.parentElement;
      if (!el || !isVisible(el)) continue;
      if (el.closest(ownSelector)) continue;
      const style = getComputedStyle(el);
      // The letters of a control stand on the fill of the control, not on the wallpaper.
      let hasOwnFill = false;
      for (let box: Element | null = el; box && box !== root && !hasOwnFill; box = box.parentElement) {
        const alpha = getComputedStyle(box).backgroundColor.match(/[\d.]+/g)?.map(Number)[3] ?? 1;
        hasOwnFill = alpha >= (box === el ? 0.15 : 0.5);
      }
      if (hasOwnFill) continue;
      if (!isLightColor(style.color)) {
        const key = `${el.className || el.tagName}:${text.slice(0, 24)}:${style.color}`;
        if (!seen.has(key)) {
          seen.add(key);
          bad.push(`${label} <${el.tagName.toLowerCase()} class="${el.className}"> "${text.slice(0, 32)}" color=${style.color}`);
        }
      }
    }
    return bad;
  }, { label: pageLabel, ownSelector: OWNED_SURFACE_SELECTOR });
}

async function paintSplitWallpaper(page: Page) {
  return page.evaluate(() => {
    const canvas = document.createElement("canvas");
    canvas.width = 1440;
    canvas.height = 900;
    const context = canvas.getContext("2d")!;
    // Keep the wallpaper slightly above the dark-ink threshold while leaving a pure black band for dark ink.
    context.fillStyle = "#000000";
    context.fillRect(0, 0, 720, 900);
    context.fillStyle = "#ffffff";
    context.fillRect(720, 0, 720, 900);
    return canvas.toDataURL();
  });
}

async function contrastWithEdge(page: Page, selectors: string[]) {
  const boxes = await page.evaluate((targets) => targets.flatMap((selector) => {
    const found: { selector: string; ink: string; left: number; top: number; width: number; height: number }[] = [];
    for (const element of document.querySelectorAll(selector)) {
      const walker = document.createTreeWalker(element, NodeFilter.SHOW_TEXT);
      while (walker.nextNode()) {
        const parent = walker.currentNode.parentElement!;
        if (!walker.currentNode.textContent!.trim() || parent.closest(".mp-sr-only")) continue;
        const range = document.createRange();
        range.selectNodeContents(walker.currentNode);
        const text = range.getBoundingClientRect();
        const box = parent.getBoundingClientRect();
        const left = Math.ceil(Math.max(text.left, box.left, 0));
        const top = Math.ceil(Math.max(text.top, box.top, 0));
        const width = Math.floor(Math.min(text.right, box.right, innerWidth)) - left;
        const height = Math.floor(Math.min(text.bottom, box.bottom, innerHeight)) - top;
        if (width <= 2 || height <= 2) continue;
        const hit = document.elementFromPoint(left + width / 2, top + height / 2);
        if (hit && element.contains(hit)) {
          found.push({ selector, ink: getComputedStyle(parent).color, left, top, width, height });
        }
      }
    }
    return found;
  }), selectors);

  for (const selector of selectors) {
    expect(boxes.some((b) => b.selector === selector), `nothing on screen for ${selector}`).toBe(true);
  }

  const withLetters = (await page.screenshot({ animations: "disabled" })).toString("base64");
  const edgeOnlyStyle = await page.addStyleTag({
    content: `${selectors.join(",")} { color: transparent !important; -webkit-text-fill-color: transparent !important; }`,
  });
  await page.waitForTimeout(40);
  const edgeOnly = (await page.screenshot({ animations: "disabled" })).toString("base64");
  await edgeOnlyStyle.evaluate((node) => node.parentNode?.removeChild(node));

  return page.evaluate(async ({ pictures, items }) => {
    const [lettersCtx, edgeCtx] = await Promise.all(pictures.map(async (data) => {
      const image = new Image();
      image.src = `data:image/png;base64,${data}`;
      await image.decode();
      const canvas = document.createElement("canvas");
      canvas.width = image.width;
      canvas.height = image.height;
      const context = canvas.getContext("2d", { willReadFrequently: true })!;
      context.drawImage(image, 0, 0);
      return context;
    }));
    const luminance = (rgb: ArrayLike<number>, at = 0) => [0.2126, 0.7152, 0.0722].reduce((sum, share, channel) => {
      const srgb = rgb[at + channel]! / 255;
      return sum + share * (srgb <= 0.04045 ? srgb / 12.92 : ((srgb + 0.055) / 1.055) ** 2.4);
    }, 0);

    const lowest: Record<string, number> = {};
    for (const { selector, ink, left, top, width, height } of items) {
      const a = lettersCtx!.getImageData(left, top, width, height).data;
      const b = edgeCtx!.getImageData(left, top, width, height).data;
      const own = luminance(ink.match(/[\d.]+/g)!.map((part) => Number(part) * (ink.startsWith("color(") ? 255 : 1)));
      const ratios: number[] = [];
      for (let i = 0; i < a.length; i += 4) {
        if (Math.abs(a[i]! - b[i]!) + Math.abs(a[i + 1]! - b[i + 1]!) + Math.abs(a[i + 2]! - b[i + 2]!) < 60) continue;
        const under = luminance(b, i);
        ratios.push((Math.max(own, under) + 0.05) / (Math.min(own, under) + 0.05));
      }
      if (!ratios.length) continue;
      ratios.sort((x, y) => x - y);
      const ratio = ratios[Math.floor(ratios.length * 0.05)] ?? 1;
      lowest[selector] = Math.min(lowest[selector] ?? Infinity, ratio);
    }
    return lowest;
  }, { pictures: [withLetters, edgeOnly], items: boxes });
}

test("lc136 bare text on a dark wallpaper always uses light ink", async ({ page }) => {
  test.setTimeout(180_000);
  await signInAt(page, 1440, "library");
  const dark = await paintWallpaper(page, ...DARK_WALL);
  await applyAppearance(page, dark, 100, 100);
  await expect(page.locator("html")).toHaveAttribute("data-page-ink", "light");

  const failures: string[] = [];
  const checkPage = async (label: string) => {
    await applyAppearance(page, dark, 100, 100);
    await expect(page.locator("html")).toHaveAttribute("data-page-ink", "light");
    failures.push(...(await findBareTextWithWrongInk(page, label)));
  };

  await checkPage("全部文件");

  await openNav(page, "影库");
  await importDemoWorks(page, 1440);
  await checkPage("影库-作品");
  for (const segment of ["演员", "系列", "标签", "片单"]) {
    await page.locator(".mp-library-sticky .mp-segmented").getByRole("button", { name: segment, exact: true }).click();
    await page.waitForTimeout(80);
    await checkPage(`影库-${segment}`);
  }

  await openNav(page, "传输");
  await expect(page.getByRole("heading", { name: "传输", exact: true })).toBeVisible();
  await checkPage("传输");

  await signInAt(page, 1440, "m4-writes");
  await openNav(page, "回收站");
  await expect(page.getByRole("option").first()).toBeVisible();
  await checkPage("回收站");

  await signInAt(page, 1440, "share-lifecycle", "&shareMode=");
  await openNav(page, "我的分享");
  await expect(page.getByRole("table", { name: "分享列表" })).toBeVisible();
  await checkPage("我的分享");

  await signInAt(page, 1440, "history-list");
  await openNav(page, "播放历史");
  await expect(page.locator(".mp-history-row").first()).toBeVisible();
  await checkPage("播放历史");

  await signInAt(page, 1440, "duplicates");
  await page.getByRole("option", { name: /旅行照片/ }).click({ button: "right" });
  await page.getByRole("menuitem", { name: "在此文件夹中查重" }).click();
  await expect(page.getByText("旅行原片.jpg", { exact: true })).toBeVisible();
  await checkPage("重复文件");

  expect(failures, failures.join("\n")).toEqual([]);
});

for (const width of [1440, 980]) {
  test(`lc136 dark card ink keeps >= 4.5:1 on split black/white wallpaper at ${width}`, async ({ page }) => {
    test.setTimeout(90_000);
    await signInAt(page, width, "m7a");
    await expect(page.locator(".mp-file-card").first()).toBeVisible();
    const split = await paintSplitWallpaper(page);
    await applyAppearance(page, split, 100, 100);
    await expect(page.locator("html")).toHaveAttribute("data-card-ink", "dark");

    const ratios = await contrastWithEdge(page, [".mp-file-card-name", ".mp-file-card-meta"]);
    for (const [selector, ratio] of Object.entries(ratios)) {
      console.log(`LC-136 width=${width} ${selector} minRatio=${ratio.toFixed(2)}`);
      expect(ratio, `width=${width} ${selector}`).toBeGreaterThanOrEqual(4.5);
    }
  });
}
