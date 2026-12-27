import fs from "node:fs";
import path from "node:path";
import { expect, test } from "@playwright/test";
import { narrowBreadcrumbRow } from "./helpers/breadcrumb";

const SCREENSHOT_DIR = path.resolve(import.meta.dirname, "../../../.local/fe01-screenshots");

test.beforeAll(() => {
  fs.mkdirSync(SCREENSHOT_DIR, { recursive: true });
});

async function waitForAnimations(page: import("@playwright/test").Page) {
  await page.evaluate(async () => {
    const animations = document.getAnimations();
    await Promise.all(animations.map((anim) => anim.finished.catch(() => undefined)));
  });
}

async function saveScreenshot(page: import("@playwright/test").Page, filename: string) {
  await waitForAnimations(page);
  const png = await page.screenshot();
  const targetPath = path.join(SCREENSHOT_DIR, filename);

  for (let attempt = 0; attempt < 6; attempt += 1) {
    const tmpPath = `${targetPath}.${process.pid}.${attempt}.tmp`;
    try {
      fs.writeFileSync(tmpPath, png);
      fs.renameSync(tmpPath, targetPath);
      return;
    } catch (err) {
      if (fs.existsSync(tmpPath)) {
        try {
          fs.unlinkSync(tmpPath);
        } catch {
          // Ignore cleanup failure for transient lock handle
        }
      }
      const code = err instanceof Error && "code" in err ? String(err.code) : "";
      if (
        attempt === 5 ||
        (code !== "UNKNOWN" && code !== "EBUSY" && code !== "EPERM" && code !== "EACCES")
      ) {
        throw err;
      }
      await page.waitForTimeout(150);
    }
  }
}

function attachLoopbackOnlyAudit(page: import("@playwright/test").Page) {
  const disallowedRequests: string[] = [];
  page.on("request", (req) => {
    const url = req.url();
    if (
      url.startsWith("data:") ||
      url.startsWith("blob:") ||
      /^https?:\/\/(127\.0\.0\.1|localhost)(:\d+)?(\/|$)/.test(url)
    ) {
      return;
    }
    disallowedRequests.push(url);
  });
  return disallowedRequests;
}

function parseRgbColor(cssColor: string): [number, number, number] {
  const match = /rgba?\(\s*([\d.]+)\s*,\s*([\d.]+)\s*,\s*([\d.]+)/.exec(cssColor);
  if (!match) {
    throw new Error(`Unsupported computed color format: ${cssColor}`);
  }
  return [Number(match[1]), Number(match[2]), Number(match[3])];
}

function relativeLuminance([r, g, b]: [number, number, number]): number {
  const toLinear = (channel: number) => {
    const srgb = channel / 255;
    return srgb <= 0.03928 ? srgb / 12.92 : ((srgb + 0.055) / 1.055) ** 2.4;
  };
  return 0.2126 * toLinear(r) + 0.7152 * toLinear(g) + 0.0722 * toLinear(b);
}

function contrastRatio(fgCss: string, bgCss: string): number {
  const l1 = relativeLuminance(parseRgbColor(fgCss));
  const l2 = relativeLuminance(parseRgbColor(bgCss));
  return (Math.max(l1, l2) + 0.05) / (Math.min(l1, l2) + 0.05);
}

test("complete happy path, offline isolation, 1440x900 & 980x700 geometry, scroll edge, and accessibility fallbacks (FE-AC-01/02/03/04/05/08/10)", async ({
  page,
}) => {
  const disallowed = attachLoopbackOnlyAudit(page);
  const consoleErrors: string[] = [];
  page.on("pageerror", (err) => consoleErrors.push(err.message));
  page.on("console", (msg) => {
    if (msg.type() === "error") {
      consoleErrors.push(msg.text());
    }
  });

  // 1440x900 pure viewport mode (?chrome=hidden)
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/?scenario=pagination&chrome=hidden");

  await expect(page.getByRole("heading", { name: "登录" })).toBeVisible();
  await saveScreenshot(page, "fe01-login-1440x900.png");

  // FE-01-IR-02 / FE-AC-10: verify login primary CTA contrast (>= 4.5:1) across default, keyboard focus, hover, and active states
  const loginBtn = page.getByRole("button", { name: "使用 Google 登录" });
  const readLoginBtnStyle = () =>
    loginBtn.evaluate((el) => {
      const cs = getComputedStyle(el);
      return {
        fg: cs.color,
        bg: cs.backgroundColor,
        outlineStyle: cs.outlineStyle,
        outlineWidth: cs.outlineWidth,
      };
    });

  const defaultLoginStyle = await readLoginBtnStyle();
  expect(contrastRatio(defaultLoginStyle.fg, defaultLoginStyle.bg)).toBeGreaterThanOrEqual(4.5);

  await page.keyboard.press("Tab");
  await expect(loginBtn).toBeFocused();
  const focusLoginStyle = await readLoginBtnStyle();
  expect(focusLoginStyle.outlineStyle).not.toBe("none");
  expect(Number.parseFloat(focusLoginStyle.outlineWidth)).toBeGreaterThanOrEqual(2);
  expect(contrastRatio(focusLoginStyle.fg, focusLoginStyle.bg)).toBeGreaterThanOrEqual(4.5);

  await loginBtn.hover();
  await page.waitForTimeout(180);
  const hoverLoginStyle = await readLoginBtnStyle();
  expect(hoverLoginStyle.bg).not.toBe(defaultLoginStyle.bg);
  expect(contrastRatio(hoverLoginStyle.fg, hoverLoginStyle.bg)).toBeGreaterThanOrEqual(4.5);

  const loginBtnBox = await loginBtn.boundingBox();
  expect(loginBtnBox).not.toBeNull();
  await page.mouse.move(
    loginBtnBox!.x + loginBtnBox!.width / 2,
    loginBtnBox!.y + loginBtnBox!.height / 2,
  );
  await page.mouse.down();
  await page.waitForTimeout(180);
  const activeLoginStyle = await readLoginBtnStyle();
  expect(contrastRatio(activeLoginStyle.fg, activeLoginStyle.bg)).toBeGreaterThanOrEqual(4.5);
  await page.mouse.move(0, 0);
  await page.mouse.up();
  await page.waitForTimeout(180);

  await loginBtn.click();
  await expect(page.getByRole("heading", { name: "全部文件" })).toBeVisible();
  await expect(page.getByRole("option", { name: /海边日记.mp4/ })).toBeVisible();

  // Check loaded font family & zero horizontal overflow at 1440x900
  const metrics1440 = await page.evaluate(() => ({
    scrollWidth: document.documentElement.scrollWidth,
    clientWidth: document.documentElement.clientWidth,
    fontFamily: getComputedStyle(document.body).fontFamily,
  }));
  expect(metrics1440.scrollWidth).toBeLessThanOrEqual(metrics1440.clientWidth);

  await saveScreenshot(page, "fe01-root-grid-1440x900.png");

  // The short first page automatically brings the continuation into range.
  await expect(page.getByText("未同步元信息.bin")).toBeVisible();
  await expect(page.getByText(/未知\s*·\s*—/)).toBeVisible();
  await expect(page.getByText("已显示全部条目")).toHaveCount(0);
  await expect(page.locator("[aria-live=polite]").filter({ hasText: "已加载 16 项" })).toHaveCount(1);

  const scrollEdge = page.getByTestId("scroll-edge");
  await expect(scrollEdge).not.toHaveClass(/mp-scroll-edge--visible/);
  await page.getByTestId("content-scroll").evaluate((el) => {
    el.scrollTop = 180;
    el.dispatchEvent(new Event("scroll"));
  });
  await expect(scrollEdge).toHaveClass(/mp-scroll-edge--visible/);
  await page.getByTestId("content-scroll").evaluate((el) => {
    el.scrollTop = 0;
    el.dispatchEvent(new Event("scroll"));
  });
  await expect(scrollEdge).not.toHaveClass(/mp-scroll-edge--visible/);

  // Select item -> toggle Grid <-> List rapidly (interruptible motion check) -> verify selection & focus preserved
  const travelCard = page.getByRole("option", { name: /海边日记.mp4/ });
  await expect(page.getByRole("button", { name: "传输", exact: true })).toBeVisible();
  await travelCard.click();
  await expect(page.getByText("已选 1 项")).toBeVisible();
  await expect(page.getByRole("button", { name: "下载到 PC" })).toBeVisible();
  await expect(page.getByLabel("已选 1 项")).toBeVisible();

  // FE-01-IR-01 / FE-AC-08: mid-flight Grid <-> List interruption continues from committed state and cleans inline styles on settle
  const listBtn = page.getByRole("button", { name: "列表视图" });
  const gridBtn = page.getByRole("button", { name: "网格视图" });
  await waitForAnimations(page);

  // FE-01-IR-01: both clicks and both looks happen inside the page. The UI-R68b view-switch motion takes 200 ms;
  // on a busy computer it ends between two calls from outside, and the second click would start a fresh
  // two-keyframe entrance instead of the interrupted one.
  const { mid: midListState, handoff: handoffGridState } = await page.evaluate(async () => {
    const frame = () => new Promise((resolve) => { requestAnimationFrame(resolve); });
    const press = (label: string) => document.querySelector<HTMLButtonElement>(`button[aria-label="${label}"]`)!.click();
    const look = (el: HTMLElement) => {
      const effect = el.getAnimations()[0]?.effect;
      return {
        opacity: Number.parseFloat(getComputedStyle(el).opacity),
        animCount: el.getAnimations().length,
        keyframeCount: effect instanceof KeyframeEffect ? effect.getKeyframes().length : 0,
      };
    };
    const list = () => document.querySelector<HTMLElement>(".mp-list-panel");
    press("列表视图");
    for (let tries = 0; !list()?.getAnimations().length && tries < 60; tries += 1) await frame();
    for (const motion of list()!.getAnimations()) motion.currentTime = 70;
    const mid = look(list()!);
    press("网格视图");
    await frame();
    return { mid, handoff: look(document.querySelector<HTMLElement>(".mp-file-grid")!) };
  });
  expect(midListState.animCount).toBeGreaterThan(0);
  expect(midListState.opacity).toBeGreaterThan(0.72);
  expect(midListState.opacity).toBeLessThan(0.99);
  expect(handoffGridState.animCount).toBeGreaterThan(0);
  expect(handoffGridState.keyframeCount).toBe(1);
  expect(handoffGridState.opacity).toBeGreaterThanOrEqual(midListState.opacity - 0.03);

  await waitForAnimations(page);
  const settledGridState = await page.locator(".mp-file-grid").evaluate((el) => {
    const cs = getComputedStyle(el);
    const htmlEl = el as HTMLElement;
    return {
      computedOpacity: cs.opacity,
      computedTransform: cs.transform,
      inlineOpacity: htmlEl.style.opacity,
      inlineTransform: htmlEl.style.transform,
      inlineClipPath: htmlEl.style.clipPath,
      animCount: el.getAnimations().length,
    };
  });
  expect(settledGridState).toEqual({
    computedOpacity: "1",
    computedTransform: "none",
    inlineOpacity: "",
    inlineTransform: "",
    inlineClipPath: "",
    animCount: 0,
  });

  await listBtn.click();
  await waitForAnimations(page);
  const settledListState = await page.locator(".mp-list-panel").evaluate((el) => {
    const cs = getComputedStyle(el);
    const htmlEl = el as HTMLElement;
    return {
      computedOpacity: cs.opacity,
      computedTransform: cs.transform,
      inlineOpacity: htmlEl.style.opacity,
      inlineTransform: htmlEl.style.transform,
      animCount: el.getAnimations().length,
    };
  });
  expect(settledListState).toEqual({
    computedOpacity: "1",
    computedTransform: "none",
    inlineOpacity: "",
    inlineTransform: "",
    animCount: 0,
  });
  await expect(listBtn).toHaveAttribute("aria-pressed", "true");
  await expect(page.getByRole("option", { name: /海边日记.mp4/ })).toHaveAttribute("aria-selected", "true");
  await expect(page.getByLabel("已选 1 项")).toBeVisible();
  await saveScreenshot(page, "fe01-root-list-1440x900.png");

  // Enter subdirectory -> clears old selection & settles AppShell M-05 without residual inline styles -> deep breadcrumb menu
  await page.getByRole("option", { name: /2026 夏季归档/ }).dblclick();
  await expect(page.getByLabel("已选 1 项")).toHaveCount(0);
  await expect(page.getByRole("option", { name: /海岸与灯塔/ })).toBeVisible();
  await waitForAnimations(page);
  const settledSlotState = await page.locator("main.mp-page-slot").evaluate((el) => {
    const cs = getComputedStyle(el);
    const htmlEl = el as HTMLElement;
    return {
      computedOpacity: cs.opacity,
      computedTransform: cs.transform,
      inlineOpacity: htmlEl.style.opacity,
      inlineTransform: htmlEl.style.transform,
    };
  });
  expect(settledSlotState).toEqual({
    computedOpacity: "1",
    computedTransform: "none",
    inlineOpacity: "",
    inlineTransform: "",
  });
  await page.getByRole("option", { name: /海岸与灯塔/ }).dblclick();
  await page.getByRole("option", { name: /精选原片/ }).dblclick();
  await page.getByRole("option", { name: /待修图/ }).dblclick();
  await expect(page.getByRole("option", { name: /导出样张/ })).toBeVisible();

  await page.setViewportSize({ width: 980, height: 700 });
  await narrowBreadcrumbRow(page);
  const overflowBtn = page.getByRole("button", { name: "展开上级目录" });
  await overflowBtn.focus();
  await page.keyboard.press("Enter");
  const menu = page.getByRole("menu", { name: "上级目录列表" });
  await expect(menu).toBeVisible();

  // Toggle reduced transparency via unified data-reduced-transparency attribute while menu is OPEN (FE-01-PR-03 / FE-AC-10)
  await page.evaluate(() => {
    document.documentElement.dataset.reducedTransparency = "true";
  });
  await expect(menu).toBeVisible();
  const rtStyle = await menu.evaluate((el) => {
    const cs = getComputedStyle(el);
    return { bg: cs.backgroundColor, backdrop: cs.backdropFilter };
  });
  expect(rtStyle.bg).toBe("rgb(255, 255, 255)");
  expect(rtStyle.backdrop === "none" || rtStyle.backdrop === "").toBe(true);
  await saveScreenshot(page, "fe01-reduced-transparency-menu-1440x900.png");

  // Menu remains keyboard-operable and navigates back to root
  await page.keyboard.press("Escape");
  await expect(menu).not.toBeVisible();
  await expect(overflowBtn).toBeFocused();
  await page.keyboard.press("Enter");
  await page.getByRole("menuitem", { name: "全部文件" }).click();
  await expect(page.getByRole("option", { name: /海边日记.mp4/ })).toBeVisible();

  // Reset reduced transparency, verify 980x700 narrow layout (grid & list) + high contrast + reduced motion + forced colors
  await page.evaluate(() => {
    delete document.documentElement.dataset.reducedTransparency;
  });
  await page.setViewportSize({ width: 980, height: 700 });
  await gridBtn.click();
  await expect(gridBtn).toHaveAttribute("aria-pressed", "true");
  const metrics980 = await page.evaluate(() => ({
    scrollWidth: document.documentElement.scrollWidth,
    clientWidth: document.documentElement.clientWidth,
  }));
  expect(metrics980.scrollWidth).toBeLessThanOrEqual(metrics980.clientWidth);
  await saveScreenshot(page, "fe01-root-grid-980x700.png");

  await page.emulateMedia({ contrast: "more", reducedMotion: "reduce" });
  await listBtn.click();
  await waitForAnimations(page);
  const hcPanelStyle = await page.locator(".mp-list-panel").evaluate((el) => {
    const cs = getComputedStyle(el);
    return {
      bg: cs.backgroundColor,
      borderWidth: cs.borderTopWidth,
      backdrop: cs.backdropFilter,
      opacity: cs.opacity,
    };
  });
  expect(hcPanelStyle.bg).toBe("rgb(255, 255, 255)");
  expect(hcPanelStyle.borderWidth).toBe("2px");
  expect(hcPanelStyle.opacity).toBe("1");
  expect(hcPanelStyle.backdrop === "none" || hcPanelStyle.backdrop === "").toBe(true);
  await saveScreenshot(page, "fe01-high-contrast-980x700.png");
  await page.emulateMedia({ forcedColors: "active" });
  await expect(page.getByRole("option", { name: /海边日记.mp4/ })).toBeVisible();

  // Verify zero non-loopback network requests & zero persistent web storage
  const storageKeys = await page.evaluate(() => ({
    local: localStorage.length,
    session: sessionStorage.length,
  }));
  expect(storageKeys).toEqual({ local: 0, session: 0 });
  expect(disallowed).toEqual([]);
  expect(consoleErrors).toEqual([]);
});

test("negative, retry, empty directory, duplicate cursor, and rapid race scenarios (FE-AC-02 / FE-AC-03)", async ({
  page,
}) => {
  // 1. Auth cancel & slow wait
  await page.goto("/?scenario=auth-slow&chrome=hidden");
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await page.getByRole("button", { name: "取消登录" }).click();
  await expect(page.getByText(/已取消本次登录/)).toBeVisible();

  // 2. Auth storage failure -> retry succeeds
  await page.goto("/?scenario=auth-storage-fail&chrome=hidden&delayMs=20");
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByText(/本地会话保存失败/)).toBeVisible();
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("heading", { name: "全部文件" })).toBeVisible();

  // 3. Root initial load fail -> retry succeeds
  await page.goto("/?scenario=root-fail-once&chrome=hidden&delayMs=20");
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByText("暂时无法读取此目录")).toBeVisible();
  await page.getByRole("button", { name: "重试" }).click();
  await expect(page.getByRole("option", { name: /海边日记.mp4/ })).toBeVisible();

  // 4. Append failure -> keeps loaded items -> retry succeeds
  await page.goto("/?scenario=append-fail-once&chrome=hidden&delayMs=20");
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("option", { name: /海边日记.mp4/ })).toBeVisible();
  await expect(page.getByText(/加载下一页失败/)).toBeVisible();
  await expect(page.getByRole("option", { name: /海边日记.mp4/ })).toBeVisible();
  await page.getByRole("button", { name: "重试下一页" }).click();
  await expect(page.getByText("海岸日出.jpg")).toBeVisible();

  // 5. Empty folder & duplicate cursor folder & rapid directory switch race
  await page.goto("/?scenario=slow-travel-race&chrome=hidden&delayMs=20");
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("option", { name: /空归档夹/ })).toBeVisible();

  await page.getByRole("option", { name: /空归档夹/ }).dblclick();
  await expect(page.getByText("此文件夹为空")).toBeVisible();
  await page.getByRole("button", { name: "返回全部文件" }).click();

  await page.getByRole("option", { name: /重复游标测试/ }).dblclick();
  await expect(page.getByText("分页样本_第1页.mp4")).toBeVisible();
  await expect(page.getByText(/检测到重复分页游标/)).toBeVisible();
  await expect(page.getByText("分页样本_第2页.jpg")).toBeVisible();
  const breadcrumbNav = page.getByRole("navigation", { name: "目录路径" });
  await breadcrumbNav.getByRole("button", { name: "全部文件" }).click();

  // Rapid switch: open 旅行照片 (700ms delay), immediately jump back to root and open 2026 夏季归档 (20ms delay)
  await page.getByRole("option", { name: /旅行照片/ }).dblclick();
  await breadcrumbNav.getByRole("button", { name: "全部文件" }).click();
  await page.getByRole("option", { name: /2026 夏季归档/ }).dblclick();
  await expect(page.getByText("归档索引.txt")).toBeVisible();
  // Wait long enough for late 旅行照片 response to settle and confirm zero pollution
  await page.waitForTimeout(800);
  await expect(page.getByText("归档索引.txt")).toBeVisible();
  await expect(page.getByText("海湾清晨.jpg")).toHaveCount(0);
});
