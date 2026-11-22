import fs from "node:fs/promises";
import path from "node:path";
import { expect, test, type Locator, type Page } from "@playwright/test";

const screenshotDir = path.resolve(import.meta.dirname, "../../../.local/fe01-screenshots");
const tolerance = 2;
const axes = ["x", "y", "width", "height"] as const;
type Box = [number, number, number, number];
type Measurement = { name: string; measured: Box; adopted: Box; crop: string };

test.use({ locale: "zh-CN", timezoneId: "Asia/Singapore", deviceScaleFactor: 1 });

async function open(page: Page, width = 1440, height = 900, scenario = "normal") {
  await page.setViewportSize({ width, height });
  await page.clock.setFixedTime(new Date("2026-11-22T20:00:00+08:00"));
  await page.goto(`/?scenario=${scenario}&chrome=hidden`);
}

async function signIn(page: Page, itemCount = 4) {
  await page.getByRole("button", { name: "发起授权登录" }).click();
  await expect(page.getByRole("option")).toHaveCount(itemCount);
}

async function settle(page: Page) {
  await page.mouse.move(0, 0);
  await page.evaluate(async () => {
    await document.fonts.ready;
    await Promise.all(Array.from(document.images, (image) => image.decode()));
    await new Promise(requestAnimationFrame);
    // The auto-dismissing toast does not move the measured layout and may unmount mid-animation.
    const layoutAnimations = document.getAnimations().filter((animation) =>
      !(animation.effect instanceof KeyframeEffect && animation.effect.target instanceof Element
        && animation.effect.target.matches(".mp-login-toast")));
    await Promise.all(layoutAnimations.map((animation) => animation.finished));
    await new Promise(requestAnimationFrame);
  });
}

async function measure(locator: Locator, name: string, adopted: Box, crop = "—"): Promise<Measurement> {
  const box = await locator.boundingBox();
  if (!box) throw new Error(`${name}: missing bounding box`);
  const measured: Box = [box.x, box.y, box.width, box.height];
  for (const [index, axis] of axes.entries()) {
    expect(Math.abs(measured[index]! - adopted[index]!), `${name} ${axis}`).toBeLessThanOrEqual(tolerance);
  }
  return { name, measured, adopted, crop };
}

async function record(page: Page, scene: string, boxes: Measurement[], fontSelector: string) {
  await fs.mkdir(screenshotDir, { recursive: true });
  const cdp = await page.context().newCDPSession(page);
  await cdp.send("DOM.enable");
  await cdp.send("CSS.enable");
  const { root } = await cdp.send("DOM.getDocument");
  const { nodeId } = await cdp.send("DOM.querySelector", { nodeId: root.nodeId, selector: fontSelector });
  const { fonts } = await cdp.send("CSS.getPlatformFontsForNode", { nodeId });
  await cdp.detach();
  const browser = page.context().browser()?.version();
  const environment = await page.evaluate(() => ({
    dpr: devicePixelRatio,
    scale: visualViewport?.scale,
    timezone: Intl.DateTimeFormat().resolvedOptions().timeZone,
    language: navigator.language,
  }));
  await page.screenshot({ path: path.join(screenshotDir, `geometry-${scene}.png`) });
  await fs.writeFile(
    path.join(screenshotDir, `geometry-${scene}.json`),
    JSON.stringify({ browser, environment, fonts, boxes }, null, 2),
  );
}

async function wallpaper(page: Page) {
  const result = await page.locator(".mp-wallpaper-img").evaluate(async (element: HTMLImageElement) => {
    await element.decode();
    const style = getComputedStyle(element);
    return {
      src: element.src,
      dimensions: [element.naturalWidth, element.naturalHeight],
      fit: style.objectFit,
      position: style.objectPosition,
    };
  });
  expect(result.dimensions).toEqual([1536, 1024]);
  expect(result.fit).toBe("cover");
  expect(result.position).toBe("50% 50%");
  return result.src;
}

const glassFilter = "blur(22px) saturate(1.35)";

async function glass(locator: Locator) {
  const filters = await locator.evaluateAll((elements) => elements.map((element) => getComputedStyle(element).backdropFilter));
  expect(filters.length).toBeGreaterThan(0);
  expect(filters).toEqual(filters.map(() => glassFilter));
}

test("45 login geometry and its shared decoded wallpaper", async ({ page }) => {
  await open(page);
  await settle(page);
  const src = await wallpaper(page);
  await glass(page.locator(".mp-login-card"));
  await record(page, "45-login", await Promise.all([
    measure(page.locator(".mp-login-brand-mini img"), "顶栏 Logo", [20, 14, 32, 32]),
    measure(page.locator(".mp-login-brand-mini-title").first(), "顶栏字标", [62, 18, 82, 24]),
    measure(page.locator(".mp-login-lang"), "语言位", [1364, 20, 56, 20]),
    measure(page.locator(".mp-login-card"), "登录卡片", [480, 335, 480, 230], "移除其余渠道与方式区"),
    measure(page.locator(".mp-login-card-brand img"), "卡内 Logo", [654, 363, 40, 40], "卡片居中，纵移 118"),
    measure(page.locator(".mp-login-card-brand span"), "卡内字标", [704, 371, 82, 24], "卡片居中，纵移 118"),
    measure(page.locator(".mp-login-title"), "标题", [512, 423, 416, 26], "卡片居中，纵移 118"),
    measure(page.locator(".mp-login-subtitle"), "副标题", [512, 457, 416, 16], "卡片居中，纵移 118"),
    measure(page.getByRole("button", { name: "发起授权登录" }), "授权按钮", [560, 493, 320, 40], "卡片居中，纵移 118"),
  ]), ".mp-login-title");
  await signIn(page);
  expect(await wallpaper(page)).toBe(src);
});

async function shellBoxes(page: Page, compact: boolean) {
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
  await expect(logout).toHaveCSS("border-radius", "10px");
  await expect(account).toHaveCSS("font-size", "14px");
  await expect(account).toHaveCSS("font-weight", "400");
  await glass(page.locator(".mp-sidebar, .mp-toolbar"));
  const boxes = [
    measure(page.locator(".mp-sidebar"), "侧栏", compact ? [16, 16, 64, 668] : [20, 20, 248, 860], "隐藏延期导航和配额"),
    measure(page.locator(".mp-toolbar"), "顶栏", compact ? [92, 16, 872, 64] : [298, 20, 1096, 64], "裁剪延期操作"),
    measure(account, "账号", compact ? [108, 38, textWidth, 20] : [318, 42, textWidth, 20], "替换搜索槽"),
    measure(logout, "退出", compact ? [812, 30, 136, 36] : [1238, 34, 136, 36], "替换尾动作"),
  ];
  if (compact) {
    boxes.push(
      measure(page.locator(".mp-page-slot"), "内容槽", [92, 100, 872, 584]),
      measure(page.locator(".mp-toolbar-more"), "更多操作", [760, 28, 40, 40]),
      measure(page.locator(".mp-view-toggle"), "视图切换", [172, 102, 76, 32]),
    );
  } else {
    boxes.push(
      measure(page.locator(".mp-sidebar-logo"), "侧栏 Logo", [36, 36, 44, 44]),
      measure(page.locator('.mp-nav-item[aria-current="page"]'), "当前项", [36, 104, 216, 44]),
      measure(page.locator(".mp-content-header"), "标题区", [298, 97, 1096, 64]),
      measure(page.locator(".mp-breadcrumb-row"), "位置行", [298, 141, 1096, 20]),
      measure(page.locator(".mp-sort-trigger"), "排序", [378, 97, 174, 36]),
      measure(page.locator(".mp-view-toggle"), "视图切换", [564, 99, 76, 32]),
    );
  }
  const chipX = compact ? 92 : 298;
  const chipY = compact ? 176 : 173;
  const chips = page.locator(".mp-filter-chip");
  boxes.push(
    measure(chips.nth(0), "全部芯片", [chipX, chipY, 52, 30]),
    measure(chips.nth(1), "文件夹芯片", [chipX + 60, chipY, 65, 30]),
    measure(chips.nth(2), "视频或文件芯片", [chipX + 133, chipY, 52, 30]),
  );
  return Promise.all(boxes);
}

async function gridBoxes(page: Page, compact: boolean) {
  const cards = page.locator(".mp-file-card");
  await glass(cards);
  const count = compact ? 3 : 4;
  const x0 = compact ? 92 : 298;
  const width = compact ? (872 - 40) / 3 : 259;
  const boxes: Measurement[] = [];
  for (let i = 0; i < 4; i++) {
    const x = x0 + (i % count) * (width + 20);
    const y = 215 + Math.floor(i / count) * 212;
    const card = cards.nth(i);
    boxes.push(
      await measure(card, `卡片 ${i + 1}`, [x, y, width, 192]),
      await measure(card.locator(".mp-file-card-thumb"), `缩略图 ${i + 1}`, [x + 13.2, y + 13.2, width - 24, 118]),
    );
  }
  return boxes;
}

async function listBoxes(page: Page, compact: boolean) {
  const x = compact ? 92 : 298;
  const width = compact ? 872 : 1096;
  const panel = page.locator(".mp-list-panel");
  const header = page.locator(".mp-list-header");
  const rows = page.locator(".mp-file-row");
  await glass(panel);
  const panelBox = await measure(panel, "列表面板", [x, 215, width, 262.4], "主组件行高 51→56");
  const bottom = panelBox.measured[1] + panelBox.measured[3];
  expect(Math.abs(bottom - 477.4)).toBeLessThanOrEqual(tolerance);
  const boxes = [
    panelBox,
    { name: "面板底边", measured: [panelBox.measured[0], bottom, panelBox.measured[2], 0] as Box,
      adopted: [x, 477.4, width, 0] as Box, crop: "随四行累计增高 20" },
    await measure(header, "表头", [x + 1.2, 216.2, width, 36]),
  ];
  await expect(header).toHaveCSS("color", "rgb(89, 89, 89)");
  await expect(header).toHaveCSS("font-size", "13px");
  await expect(header).toHaveCSS("font-weight", "400");
  await expect(header).toHaveCSS("grid-template-columns", `${width - 499}px 159px 276px 32px`);
  for (const label of ["名称", "大小", "修改时间"]) {
    await expect(header.getByText(label)).toBeVisible();
  }
  for (let i = 0; i < 4; i++) {
    const row = rows.nth(i);
    boxes.push(await measure(row, `文件行 ${i + 1}`, [x + 1.2, 252.2 + 56 * i, width, 56], "主组件行高 51→56"));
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
    await expect(page.getByText("云盘 / 根目录 · 4 个项目")).toBeVisible();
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
    const boxes = await shellBoxes(page, compact);
    if (!compact) {
      boxes.push(await measure(page.locator(".mp-page-title"), "标题文本", [298, 105, 68, 20]));
    }
    boxes.push(...(list ? await listBoxes(page, compact) : await gridBoxes(page, compact)));
    await record(page, scene, boxes, ".mp-toolbar-account");
    if (scene === "37-subdir") {
      const breadcrumb = page.getByRole("navigation", { name: "目录路径" });
      const ancestor = breadcrumb.getByRole("button", { name: "全部文件" });
      const locationColor = "rgb(53, 53, 53)";
      await expect(breadcrumb.locator('[aria-current="location"]')).toHaveCSS("color", locationColor);
      await expect(ancestor).toHaveCSS("color", locationColor);
      await expect(ancestor).toHaveCSS("cursor", "pointer");

      await page.getByRole("button", { name: "列表视图" }).focus();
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
  for (const [width, sidebarWidth, toolbarX, inset] of [[1119, 64, 92, 16], [1120, 64, 92, 16], [1121, 248, 298, 46]] as const) {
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
  const adopted: Box = [298, 215, 1096, 192];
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
  await page.getByRole("button", { name: "展开上级目录" }).click();
  await glass(page.getByRole("menu"));
  await page.getByRole("menuitem", { name: "全部文件" }).click();
  await page.getByRole("option", { name: /空归档夹/ }).dblclick();
  await expect(page.getByRole("heading", { name: "此文件夹为空" })).toBeVisible();
  await glass(page.locator(".mp-empty-icon"));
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
