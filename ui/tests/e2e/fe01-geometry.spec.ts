import fs from "node:fs/promises";
import path from "node:path";
import { expect, test, type Page } from "@playwright/test";
import {
  type Box, type Measurement, contentPanel, contentSolid, elevatedGlass, emptyIcon,
  expectSurface, glass, measure, open, record, screenshotDir, settle, signIn, tolerance, wallpaper,
} from "./fe01-geometry-helpers";
import { narrowBreadcrumbRow } from "./helpers/breadcrumb";

test.use({ locale: "zh-CN", timezoneId: "Asia/Singapore", deviceScaleFactor: 1 });

test("45 login geometry and its shared decoded wallpaper", async ({ page }) => {
  await open(page);
  await expect(page.locator('.mp-login-screen[data-login-motion="idle"]')).toBeVisible();
  await settle(page);
  const src = await wallpaper(page);
  await expectSurface(page.locator(".mp-login-card"), elevatedGlass);
  await record(page, "45-login", await Promise.all([
    measure(page.locator(".mp-login-brand-mini img"), "顶栏 Logo", [20, 14, 32, 32]),
    measure(page.locator(".mp-login-brand-mini-title").first(), "顶栏字标", [62, 18, 82, 24]),
    // AUTH-2B UI-L1: three provider buttons + quick-operation row replace the single CTA (R5).
    measure(page.locator(".mp-login-card"), "登录卡片", [480, 222, 480, 456], "多方式登录后高度 230→456"),
    measure(page.locator(".mp-login-card-brand img"), "卡内 Logo", [654, 251, 40, 40], "卡片居中"),
    measure(page.locator(".mp-login-card-brand .mp-login-brand-mini-title"), "卡内字标", [704, 259, 82, 24], "卡片居中"),
    measure(page.locator(".mp-login-title"), "标题", [513, 311, 414, 26], "卡片居中"),
    measure(page.locator(".mp-login-subtitle"), "副标题", [513, 345, 414, 16], "卡片居中"),
    measure(page.getByRole("button", { name: "使用 Google 登录" }), "Google 按钮", [513, 377, 414, 44], "AUTH-2B 全宽按钮"),
    measure(page.getByRole("button", { name: "使用 Facebook 登录" }), "Facebook 按钮", [513, 431, 414, 44], "AUTH-2B 全宽按钮"),
    measure(page.getByRole("button", { name: "使用 Apple 登录" }), "Apple 按钮", [513, 485, 414, 44], "AUTH-2B 全宽按钮"),
    measure(page.getByRole("button", { name: "手机", exact: true }), "手机入口", [554, 583, 84, 62], "快捷入口行"),
    measure(page.getByRole("button", { name: "邮箱", exact: true }), "邮箱入口", [678, 583, 84, 62], "快捷入口行"),
    measure(page.getByRole("button", { name: "扫码", exact: true }), "扫码入口", [803, 583, 84, 62], "快捷入口行"),
  ]), ".mp-login-title");
  await signIn(page);
  expect(await wallpaper(page)).toBe(src);
});

async function shellBoxes(page: Page, compact: boolean, subdir = false) {
  const account = page.locator(".mp-toolbar-account");
  await expect(account).toHaveText("演示账号 A");
  const textWidth = await account.evaluate((element) => {
    const style = getComputedStyle(element);
    const ctx = document.createElement("canvas").getContext("2d")!;
    ctx.font = `400 14px ${style.fontFamily}`;
    return ctx.measureText(element.textContent!).width;
  });
  const logout = page.getByRole("button", { name: "退出登录" });
  await expect(logout).toHaveCSS("background-color", "rgb(255, 255, 255)");
  await expect(logout).toHaveCSS("border-radius", "12px");
  await expect(account).toHaveCSS("font-size", "14px");
  await expect(account).toHaveCSS("font-weight", "400");
  const expectedShellRadius = compact ? "20px" : "24px";
  const sidebar = page.locator(".mp-sidebar");
  const toolbar = page.locator(".mp-toolbar");
  await expect(sidebar).toHaveCSS("border-top-left-radius", "0px");
  await expect(sidebar).toHaveCSS("border-top-right-radius", "0px");
  await expect(sidebar).toHaveCSS("border-bottom-left-radius", "0px");
  await expect(sidebar).toHaveCSS("border-bottom-right-radius", expectedShellRadius);
  await expect(toolbar).toHaveCSS("border-top-left-radius", "0px");
  await expect(toolbar).toHaveCSS("border-top-right-radius", "0px");
  await expect(toolbar).toHaveCSS("border-bottom-left-radius", expectedShellRadius);
  await expect(toolbar).toHaveCSS("border-bottom-right-radius", expectedShellRadius);
  await expect(page.locator(".mp-nav-item").first()).toHaveCSS("border-radius", "8px");
  await expectSurface(page.locator(".mp-sidebar, .mp-toolbar"), glass);
  const boxes = [
    measure(page.locator(".mp-sidebar"), "侧栏", compact ? [0, 0, 64, 700] : [0, 0, 248, 900], "隐藏延期导航和配额"),
    measure(page.locator(".mp-toolbar"), "顶栏", compact ? [76, 0, 904, 64] : [278, 0, 1162, 64], "裁剪延期操作"),
    measure(account, "账号", compact ? [92, 22, textWidth, 20] : [298, 22, textWidth, 20], "替换搜索槽"),
    measure(logout, "退出", compact ? [828, 14, 136, 36] : [1284, 14, 136, 36], "替换尾动作"),
  ];
  if (compact) {
    boxes.push(
      // 2026-12-11 floating-ball clearance: with a list on screen the scroller reserves
      // padding-bottom 84 (content.css `.mp-content-scroll:has([role=listbox]…) { padding-bottom: 84px }`),
      // so the slot's 100% min-height stops 84 px above the viewport bottom (572 → 488).
      measure(page.locator(".mp-page-slot"), "内容槽", [76, 128, 888, 488]),
      // UXC-A + unified trailing 32px refresh button (+8px gap = 40px shift).
      // SEL-R2 (2026-12-13): the 56 px 全选 button + 12 px gap moved sort and view toggle 68 px left.
      measure(page.locator(".mp-sort-icon"), "排序", [736, 86, 32, 32]),
      measure(page.locator(".mp-view-toggle"), "视图切换", [780, 86, 76, 32]),
    );
  } else {
    boxes.push(
      measure(page.locator(".mp-sidebar-logo"), "侧栏 Logo", [16, 16, 44, 44]),
      measure(page.locator('.mp-nav-item[aria-current="page"]'), "当前项", [16, 84, 216, 44]),
      // SEL-R2 (2026-12-13): 全选 (56 px + 12 px gap) sits after the tools, so they move 68 px left.
      measure(page.locator(".mp-sort-trigger"), "排序", [1024, 77, 174, 36]),
      measure(page.locator(".mp-view-toggle"), "视图切换", [1210, 79, 76, 32]),
    );
    // UXC-B: the plain root has no location row; only a subdirectory keeps its path row.
    if (subdir) boxes.push(measure(page.locator(".mp-breadcrumb-row"), "位置行", [278, 121, 1116, 20]));
  }
  const rootOffset = subdir ? 0 : 20;
  const chipX = compact ? 76 : 278;
  const chipY = (compact ? 160 : 153) - rootOffset;
  const chips = page.locator(".mp-filter-chip");
  boxes.push(
    // CONS-R16 (2026-12-15): chips size to their content (12 px inline padding), so
    // 全部 = 50, 文件夹 = 63 and the next chip starts after each one + 8 px gap.
    measure(chips.nth(0), "全部芯片", [chipX, chipY, 50, 30]),
    measure(chips.nth(1), "文件夹芯片", [chipX + 58, chipY, 63, 30]),
    measure(chips.nth(2), "视频或文件芯片", [chipX + 129, chipY, 50, 30]),
  );
  return Promise.all(boxes);
}
async function gridBoxes(page: Page, compact: boolean, subdir = false) {
  const cards = page.locator(".mp-file-card");
  await expectSurface(cards, contentSolid);
  const count = compact ? 3 : 4;
  const x0 = compact ? 76 : 278;
  // UI-39 (round 015): 12 px between the chips and the first row at 980 too (it was 9 px there).
  const y0 = (compact ? 202 : 195) - (subdir ? 0 : 20);
  const width = compact ? (888 - 40) / 3 : 264;
  const boxes: Measurement[] = [];
  for (let i = 0; i < 4; i++) {
    const x = x0 + (i % count) * (width + 20);
    const y = y0 + Math.floor(i / count) * 212;
    const card = cards.nth(i);
    boxes.push(
      await measure(card, `卡片 ${i + 1}`, [x, y, width, 192]),
      await measure(card.locator(".mp-file-card-thumb"), `缩略图 ${i + 1}`, [x + 13.2, y + 13.2, width - 24, 118]),
    );
  }
  return boxes;
}

async function listBoxes(page: Page, compact: boolean, subdir = false) {
  const x = compact ? 76 : 278;
  const y = (compact ? 202 : 195) - (subdir ? 0 : 20);
  const width = compact ? 888 : 1116;
  const panel = page.locator(".mp-list-panel");
  const header = page.locator(".mp-list-header");
  const rows = page.locator(".mp-file-row");
  await expectSurface(panel, contentPanel);
  const panelBox = await measure(panel, "列表面板", [x, y, width, 260], "主组件行高 51→56");
  const bottom = panelBox.measured[1] + panelBox.measured[3];
  expect(Math.abs(bottom - (y + 260))).toBeLessThanOrEqual(tolerance);
  const boxes = [
    panelBox,
    { name: "面板底边", measured: [panelBox.measured[0], bottom, panelBox.measured[2], 0] as Box,
      adopted: [x, y + 260, width, 0] as Box, crop: "随四行累计增高 20" },
    await measure(header, "表头", [x, y, width + 2, 36]),
  ];
  await expect(header).toHaveCSS("color", "rgb(89, 89, 89)");
  await expect(header).toHaveCSS("font-size", "13px");
  await expect(header).toHaveCSS("font-weight", "400");
  await expect(header).toHaveCSS("grid-template-columns", `${width - 497}px 159px 276px 32px`);
  for (const label of ["名称", "大小", "修改时间"]) {
    await expect(header.getByText(label)).toBeVisible();
  }
  for (let i = 0; i < 4; i++) {
    const row = rows.nth(i);
    boxes.push(await measure(row, `文件行 ${i + 1}`, [x, y + 36 + 56 * i, width + 2, 56], "主组件行高 51→56"));
    await expect(row.locator(".mp-file-row-name")).toBeVisible();
    await expect(row.locator(".mp-list-size")).toBeVisible();
    await expect(row.locator(".mp-file-row-cell").last()).toBeVisible();
  }
  return boxes;
}

for (const scene of ["306-grid", "229-list", "37-subdir", "980-grid", "980-list"] as const) {
  test(`${scene} fixed static scene geometry`, async ({ page }) => {
    const compact = scene.startsWith("980");
    await open(page, compact ? 980 : 1440, compact ? 700 : 900);
    await signIn(page);
    // UXC-B: the root title already names the location; no location row is rendered.
    await expect(page.getByText("云盘 / 根目录")).toHaveCount(0);
    await expect(page.getByRole("navigation", { name: "目录路径" })).toHaveCount(0);
    await expect(page.getByRole("option").first()).toContainText("今天 18:12");
    await expect(page.getByRole("button", { name: "加载更多" })).toHaveCount(0);
    if (scene === "37-subdir") {
      await page.getByRole("option", { name: /旅行照片/ }).dblclick();
      for (const name of ["海湾清晨.jpg", "灯塔远眺.mp4", "拍摄笔记.md", "海岸与灯塔"]) {
        await expect(page.getByRole("option").filter({ hasText: name })).toBeVisible();
      }
      const breadcrumb = page.getByRole("navigation", { name: "目录路径" });
      await expect(breadcrumb.getByRole("button", { name: "全部文件" })).toBeEnabled();
      await expect(breadcrumb.locator('[aria-current="location"]')).toHaveText("旅行照片");
      await expect(breadcrumb).not.toContainText("个项目");
      await expect(page.getByRole("button", { name: "加载更多" })).toHaveCount(0);
    }
    const list = scene.endsWith("list");
    if (list) await page.getByRole("button", { name: "列表视图" }).click();
    await settle(page);
    const isSubdir = scene === "37-subdir";
    const boxes = await shellBoxes(page, compact, isSubdir);
    if (!compact) {
      // HDR-2: the back action and its 12px gap sit before the title; the title keeps its text width
      // and the trailing controls are pushed to the row end by their own auto margin.
      const titleX = scene === "37-subdir" ? 322 : 278;
      boxes.push(await measure(page.locator(".mp-page-title"), "标题文本", [titleX, 85, 68, 20]));
    }
    boxes.push(...(list ? await listBoxes(page, compact, isSubdir) : await gridBoxes(page, compact, isSubdir)));
    await record(page, scene, boxes, ".mp-toolbar-account");
    if (scene === "37-subdir") {
      const breadcrumb = page.getByRole("navigation", { name: "目录路径" });
      const ancestor = breadcrumb.getByRole("button", { name: "全部文件" });
      // UI-74: the path stands on the wallpaper and takes its ink.
      const locationColor = "rgb(32, 33, 36)";
      await expect(breadcrumb.locator('[aria-current="location"]')).toHaveCSS("color", locationColor);
      await expect(ancestor).toHaveCSS("color", locationColor);
      await expect(ancestor).toHaveCSS("cursor", "pointer");

      await page.getByRole("button", { name: "列表视图" }).focus();
      // Tab stops on the unified trailing 刷新 button, then lands on the breadcrumb.
      await page.keyboard.press("Tab");
      await expect(page.getByRole("button", { name: "刷新", exact: true })).toBeFocused();
      // SEL-R2: the title row's 全选 button is the next stop before the breadcrumb.
      await page.keyboard.press("Tab");
      await expect(page.getByRole("button", { name: "全选", exact: true })).toBeFocused();
      await page.keyboard.press("Tab");
      await expect(ancestor).toBeFocused();
      await expect(ancestor).toHaveCSS("outline-style", "solid");
      await expect(ancestor).toHaveCSS("outline-width", "2px");

      await ancestor.hover();
      await expect(ancestor).toHaveCSS("text-decoration-line", "underline");
      await expect(ancestor).toHaveCSS("color", locationColor);
    }
  });
}
test("list and shell switch at the adopted breakpoint edges", async ({ page }) => {
  await open(page, 899, 700);
  await signIn(page);
  await page.getByRole("button", { name: "列表视图" }).click();
  const row = page.locator(".mp-file-row").first();
  const size = page.locator(".mp-list-size");
  for (const [width, height] of [[899, 40], [900, 56], [901, 56]] as const) {
    await page.setViewportSize({ width, height: 700 });
    await settle(page);
    expect((await row.boundingBox())?.height).toBe(height);
    for (const cell of await size.all()) {
      if (width < 900) await expect(cell).toBeHidden();
      else await expect(cell).toBeVisible();
    }
  }
  const sidebar = page.locator(".mp-sidebar");
  const toolbar = page.locator(".mp-toolbar");
  for (const [width, sidebarWidth, toolbarX, inset] of [[1119, 64, 76, 16], [1120, 64, 76, 16], [1121, 248, 278, 46]] as const) {
    await page.setViewportSize({ width, height: 700 });
    expect((await sidebar.boundingBox())?.width).toBe(sidebarWidth);
    expect((await toolbar.boundingBox())?.x).toBe(toolbarX);
    const box = (await row.boundingBox())!;
    expect(Math.abs((box.x + box.width) - (width - inset))).toBeLessThanOrEqual(tolerance);
  }
});

test("the collection tolerance rejects a displaced start and a shortened right edge", async ({ page }) => {
  await open(page);
  await signIn(page);
  await settle(page);
  const collection = page.locator(".mp-file-grid");
  // UXC-B: without the root location row the grid starts 20 px higher.
  const adopted: Box = [278, 175, 1116, 192];
  await measure(collection, "集合", adopted);

  const displaced = await page.addStyleTag({ content: ".mp-file-grid { position: relative; top: 3px; }" });
  await expect(measure(collection, "集合", adopted)).rejects.toThrow("集合 y");
  await displaced.evaluate((node) => node.parentNode?.removeChild(node));
  await measure(collection, "集合", adopted);

  const shortened = await page.addStyleTag({ content: ".mp-file-grid { width: calc(100% - 3px); }" });
  await expect(measure(collection, "集合", adopted)).rejects.toThrow("集合 width");
  await shortened.evaluate((node) => node.parentNode?.removeChild(node));
  await measure(collection, "集合", adopted);

  await page.setViewportSize({ width: 1440, height: 360 });
  const scroll = page.getByTestId("content-scroll");
  expect(await scroll.evaluate((element) => element.scrollHeight > element.clientHeight)).toBe(true);
  await measure(collection, "滚动条可用时的集合", adopted);
});

test("the path menu and empty directory use the same light-glass filter", async ({ page }) => {
  await open(page, 980, 700, "pagination");
  await signIn(page, 16);
  for (const name of [/2026 夏季归档/, /海岸与灯塔/, /精选原片/]) {
    await page.getByRole("option", { name }).dblclick();
  }
  await narrowBreadcrumbRow(page);
  await page.getByRole("button", { name: "展开上级目录" }).click();
  await expectSurface(page.getByRole("menu"), elevatedGlass);
  await page.getByRole("menuitem", { name: "全部文件" }).click();
  await page.getByRole("option", { name: /空归档夹/ }).dblclick();
  await expect(page.getByRole("heading", { name: "此文件夹为空" })).toBeVisible();
  await expectSurface(page.locator(".mp-empty-icon"), emptyIcon);
});

const testWallpaper = `<svg xmlns="http://www.w3.org/2000/svg" width="1440" height="900">
  <defs><pattern id="detail" width="52" height="52" patternUnits="userSpaceOnUse">
    <path fill="#faf8f2" d="M0 0h52v52H0z"/>
    <path fill="#90a6c4" d="M0 0h26v26H0zM26 26h26v26H26z"/>
    <path stroke="#fff" stroke-width="2" d="M0 26L26 0M26 52L52 26"/>
  </pattern></defs>
  <path fill="url(#detail)" d="M0 0h1440v900H0z"/>
</svg>`;

async function contrastSamples(page: Page, selectors: string[]) {
  const samples = await page.evaluate((targets) => targets.flatMap((selector) =>
    Array.from(document.querySelectorAll(selector), (element, index) => {
      const range = document.createRange();
      range.selectNodeContents(element);
      const rect = range.getBoundingClientRect();
      return {
        selector,
        index,
        color: getComputedStyle(element).color,
        x: Math.ceil(rect.left),
        y: Math.ceil(rect.top),
        width: Math.floor(rect.right) - Math.ceil(rect.left),
        height: Math.floor(rect.bottom) - Math.ceil(rect.top),
      };
    }),
  ), selectors);
  const hidden = await page.addStyleTag({ content: `${selectors.join(",")} { color: transparent !important; }` });
  const png = await page.screenshot();
  await hidden.evaluate((node) => node.parentNode?.removeChild(node));
  return page.evaluate(async ({ pngUrl, samples }) => {
    const image = new Image();
    image.src = pngUrl;
    await image.decode();
    const canvas = document.createElement("canvas");
    canvas.width = image.width;
    canvas.height = image.height;
    const context = canvas.getContext("2d")!;
    context.drawImage(image, 0, 0);
    const luminance = ([r, g, b]: number[]) => {
      const linear = (channel: number) => {
        const srgb = channel / 255;
        return srgb <= 0.04045 ? srgb / 12.92 : ((srgb + 0.055) / 1.055) ** 2.4;
      };
      return 0.2126 * linear(r!) + 0.7152 * linear(g!) + 0.0722 * linear(b!);
    };
    return samples.map(({ selector, index, color, x, y, width, height }) => {
      const foreground = luminance(color.match(/[\d.]+/g)!.slice(0, 3).map(Number));
      const pixels = context.getImageData(x, y, width, height).data;
      let minimum = Infinity;
      for (let i = 0; i < pixels.length; i += 4) {
        const background = luminance([pixels[i]!, pixels[i + 1]!, pixels[i + 2]!]);
        const ratio = (Math.max(foreground, background) + 0.05) / (Math.min(foreground, background) + 0.05);
        minimum = Math.min(minimum, ratio);
      }
      return { selector, index, minimum };
    });
  }, { pngUrl: `data:image/png;base64,${png.toString("base64")}`, samples });
}

for (const [width, height] of [[1440, 900], [980, 700]]) {
  test(`composited text contrast, design and detailed test wallpaper at ${width}`, async ({ page }) => {
    const results = [];
    for (const detailed of [false, true]) {
      await open(page, width, height);
      if (detailed) {
        await page.addStyleTag({
          content: `.mp-wallpaper-img { content: url("data:image/svg+xml,${encodeURIComponent(testWallpaper)}"); }`,
        });
      }
      await settle(page);
      const login = await contrastSamples(page, [".mp-login-title", ".mp-login-subtitle", ".mp-login-cta"]);
      await signIn(page);
      await settle(page);
      const grid = await contrastSamples(page, [".mp-toolbar-account", ".mp-breadcrumb-row", ".mp-file-card-name", ".mp-file-card-meta"]);
      await page.getByRole("button", { name: "列表视图" }).click();
      await settle(page);
      const list = await contrastSamples(page, [".mp-list-header span", ".mp-file-row-name", ".mp-file-row-cell"]);
      results.push({ wallpaper: detailed ? "detailed" : "figma", login, grid, list });
      const samples = [...login, ...grid, ...list];
      for (const { selector, index, minimum } of samples) {
        expect.soft(minimum, `${detailed ? "detailed" : "figma"} ${selector} [${index}]`)
          .toBeGreaterThanOrEqual(selector === ".mp-login-title" ? 3 : 4.5);
      }
    }
    await fs.mkdir(screenshotDir, { recursive: true });
    await fs.writeFile(path.join(screenshotDir, `contrast-${width}.json`), JSON.stringify(results, null, 2));
  });
}
