import fs from "node:fs";
import path from "node:path";
import { expect, test, type Page } from "@playwright/test";

const SHOTS_DIR = path.resolve(import.meta.dirname, "../../../.local/m8b-ui-shots");

function srgbToLuminance(r: number, g: number, b: number): number {
  const linear = [r, g, b].map((c) => {
    const s = c / 255;
    return s <= 0.03928 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * linear[0]! + 0.7152 * linear[1]! + 0.0722 * linear[2]!;
}

function parseRgb(color: string): [number, number, number] {
  const m = color.match(/rgba?\((\d+),\s*(\d+),\s*(\d+)/);
  if (!m) throw new Error(`Cannot parse color: ${color}`);
  return [Number(m[1]), Number(m[2]), Number(m[3])];
}

function contrastRatio(fg: string, bg: string): number {
  const l1 = srgbToLuminance(...parseRgb(fg));
  const l2 = srgbToLuminance(...parseRgb(bg));
  return (Math.max(l1, l2) + 0.05) / (Math.min(l1, l2) + 0.05);
}

async function assertNoOverflowAndChromeInside(page: Page, width: number, height: number) {
  const metrics = await page.evaluate(() => {
    const d = document.documentElement;
    const bodyStyle = getComputedStyle(document.body);
    return {
      scrollW: d.scrollWidth,
      clientW: d.clientWidth,
      scrollH: d.scrollHeight,
      clientH: d.clientHeight,
      bodyMargin: bodyStyle.margin,
      videoCount: document.querySelectorAll("video").length,
    };
  });
  expect(metrics.bodyMargin).toBe("0px");
  expect(metrics.videoCount).toBe(0);
  expect(metrics.scrollW).toBeLessThanOrEqual(metrics.clientW);
  expect(metrics.scrollH).toBeLessThanOrEqual(metrics.clientH);

  const surfaceBox = await page.getByTestId("player-native-surface").boundingBox();
  expect(surfaceBox).toEqual({ x: 0, y: 0, width, height });

  const criticalLocators = [
    page.getByRole("button", { name: "关闭窗口" }),
    page.getByTestId("player-current-time"),
    page.getByTestId("player-duration-time"),
    page.getByRole("button", { name: "播放设置" }),
  ];
  for (const loc of criticalLocators) {
    const box = await loc.boundingBox();
    expect(box).not.toBeNull();
    expect(box!.x).toBeGreaterThanOrEqual(0);
    expect(box!.y).toBeGreaterThanOrEqual(0);
    expect(box!.x + box!.width).toBeLessThanOrEqual(width + 0.5);
    expect(box!.y + box!.height).toBeLessThanOrEqual(height + 0.5);
  }
}

test.beforeAll(() => {
  fs.mkdirSync(SHOTS_DIR, { recursive: true });
});

test("PERF-V1 B: switch click shows the cover immediately and coalesces a second click", async ({ page }) => {
  const errors: string[] = [];
  page.on("pageerror", (e) => errors.push(e.message));
  page.on("console", (msg) => {
    if (msg.type() === "error") errors.push(msg.text());
  });

  await page.setViewportSize({ width: 1440, height: 720 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("/viewer.html?scenario=player-switch");
  await expect(page.getByRole("main", { name: "视频播放器" })).toBeVisible();

  const next = page.locator(".mp-viewer-side-nav--next");
  await next.click();
  // VWR-B16: the cover is in the click render, not after the IPC returns.
  await expect(page.getByRole("status", { name: "正在加载" })).toBeVisible();
  await expect(page.locator(".mp-player-loading-cover")).toHaveClass(/mp-player-loading-cover--loading/);
  // A second click while the switch is in flight is coalesced, not dropped.
  await next.click();
  await expect(page.getByRole("status", { name: "正在加载" })).toBeVisible();

  // Net landing is two items ahead, then the cover fades with the new session.
  await expect(page.getByRole("listitem", { name: "展览记录_3.mp4" })).toHaveAttribute("aria-current", "true");
  await expect(page.locator(".mp-player-loading-cover")).toHaveCount(0);
  await page.screenshot({ path: path.join(SHOTS_DIR, "player-switch-landed-1440.png") });
  expect(errors).toEqual([]);
});

// VWR-B17 supersedes M8-R96c here: once the opened entry is known, the
// loading cover also shows that entry's (dimmed) poster.
test("VWR-B17 loading cover shows black stage, circular indicator and the entry poster at 1440 and 980", async ({ page }) => {
  const shotsDir = "C:/Users/guany/Desktop/MyPikPak/.local/executor-logs/r96c-shots";
  fs.mkdirSync(shotsDir, { recursive: true });
  for (const width of [1440, 980]) {
    await page.setViewportSize({ width, height: 720 });
    await page.goto("/viewer.html?scenario=player-loading");
    await expect(page.getByRole("status", { name: "正在加载" })).toBeVisible();
    await expect(page.locator(".mp-player-loading-cover")).toHaveClass(/mp-player-loading-cover--loading/);
    await expect(page.locator(".mp-player-loading-ring")).toBeVisible();
    await expect(page.locator(".mp-player-loading-cover img")).toBeVisible();
    await page.screenshot({ path: path.join(shotsDir, `loading-cover-${width}.png`) });
  }
});

// VWR-B17: a player window's first paint is the black loading cover (with the
// spinner), the entry poster appears best effort, and the cover fades out
// when the session starts — the window no longer waits for the first frame.
test("VWR-B17 player open paints the cover, shows the poster, and fades after start", async ({ page }) => {
  const errors: string[] = [];
  page.on("pageerror", (e) => errors.push(e.message));
  page.on("console", (msg) => {
    if (msg.type() === "error") errors.push(msg.text());
  });

  await page.setViewportSize({ width: 1440, height: 720 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  // Keep the preview's 300 ms first-frame timer pending until the cover is inspected.
  const start = new Date("2026-01-01T00:00:00Z");
  await page.clock.install({ time: start });
  await page.clock.pauseAt(new Date(start.getTime() + 60_000));
  await page.goto("/viewer.html?kind=player&scenario=player-open-fade");

  await expect(page.getByRole("main", { name: "视频播放器" })).toBeVisible();
  await expect(page.locator(".mp-player-loading-cover")).toHaveClass(/mp-player-loading-cover--loading/);
  await expect(page.getByRole("status", { name: "正在加载" })).toBeVisible();
  await expect(page.locator(".mp-player-loading-cover img")).toBeVisible();

  // The session starts ~300 ms in; the cover fades and unmounts.
  await page.clock.resume();
  await expect(page.locator(".mp-player-loading-cover")).toHaveCount(0, { timeout: 5_000 });
  await expect(page.getByTestId("player-native-surface")).toBeVisible();
  await page.screenshot({ path: path.join(SHOTS_DIR, "player-open-fade-started.png") });
  expect(errors).toEqual([]);
});

test("landscape playing, viewport matrix (1320x860, 1100x700, 480x480), no video element, no console errors", async ({ page }) => {
  const errors: string[] = [];
  page.on("pageerror", (e) => errors.push(e.message));
  page.on("console", (msg) => {
    if (msg.type() === "error") errors.push(msg.text());
  });

  await page.emulateMedia({ reducedMotion: "reduce" });
  const viewports = [
    [1320, 860, "player-landscape-playing.png"],
    [1100, 700, "player-1100x700.png"],
    [480, 480, "player-480x480.png"],
  ] as const;

  for (const [w, h, shotName] of viewports) {
    await page.setViewportSize({ width: w, height: h });
    await page.goto("/viewer.html?scenario=player-landscape-playing");
    await expect(page.getByRole("main", { name: "视频播放器" })).toBeVisible();
    const nativeSurface = page.getByTestId("player-native-surface");
    await expect(nativeSurface).toHaveCSS("border-top-width", "0px");
    await expect(nativeSurface).toHaveCSS("background-color", "rgba(0, 0, 0, 0)");
    await expect(page.locator(".mp-player-placeholder, .mp-viewer-overlay-card")).toHaveCount(0);
    await expect(page.getByTestId("player-current-time")).toHaveText("0:03:18");
    await expect(page.getByTestId("player-duration-time")).toHaveText("1:12:24");

    const timeBox = await page.getByTestId("player-current-time").boundingBox();
    expect(Math.round(timeBox!.width)).toBe(64);

    const fg = await page.getByTestId("player-current-time").evaluate((el) => getComputedStyle(el).color);
    expect(contrastRatio(fg, "rgb(20, 24, 32)")).toBeGreaterThanOrEqual(4.5);

    await assertNoOverflowAndChromeInside(page, w, h);
    await page.screenshot({ path: path.join(SHOTS_DIR, shotName) });
  }
  expect(errors).toEqual([]);
});

// FB-27 / W2E-R1 (orchestrator ruling 2026-12-19): the viewer entry loads the shared component
// stylesheet, so player overlay IconButtons keep the golden look (golden-m8-b: flat transparent
// buttons, white icons) instead of a browser-default white button box.
test("player overlay IconButtons are flat transparent with white icons, not UA buttons", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("/viewer.html?scenario=player-landscape-playing");
  await expect(page.getByRole("button", { name: "播放设置" })).toBeVisible();
  const buttons = await page.evaluate(() =>
    [...document.querySelectorAll<HTMLElement>(".mp-player-root .mp-icon-button--overlay")].map((el) => {
      const style = getComputedStyle(el);
      return { label: el.getAttribute("aria-label"), background: style.backgroundColor, border: style.borderTopStyle, color: style.color };
    }),
  );
  expect(buttons.length).toBeGreaterThan(0);
  for (const button of buttons) {
    expect(button.background, `overlay IconButton ${button.label} background`).toBe("rgba(0, 0, 0, 0)");
    expect(button.border, `overlay IconButton ${button.label} border`).not.toBe("outset");
    expect(button.color, `overlay IconButton ${button.label} icon colour`).toBe("rgb(255, 255, 255)");
  }
});

test("portrait paused at 544x992", async ({ page }) => {
  const errors: string[] = [];
  page.on("pageerror", (e) => errors.push(e.message));
  await page.setViewportSize({ width: 544, height: 992 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("/viewer.html?scenario=player-portrait-paused");

  await expect(page.getByRole("button", { name: "播放", exact: true })).toBeVisible();
  await expect(page.getByTestId("player-current-time")).toHaveText("0:00");
  await expect(page.getByTestId("player-duration-time")).toHaveText("4:05");
  await assertNoOverflowAndChromeInside(page, 544, 992);
  await page.screenshot({ path: path.join(SHOTS_DIR, "player-portrait-paused.png") });
  expect(errors).toEqual([]);
});

test("menus, anchored popovers, tabs, fullscreen, keyboard path, and focus order", async ({ page }) => {
  await page.setViewportSize({ width: 1320, height: 860 });
  await page.emulateMedia({ reducedMotion: "reduce" });

  // Resume notice
  await page.goto("/viewer.html?scenario=player-resume");
  await expect(page.getByText("已从 0:03:18 继续播放")).toBeVisible();
  await page.screenshot({ path: path.join(SHOTS_DIR, "player-resume.png") });

  // Quality menu anchored above quality button
  await page.goto("/viewer.html?scenario=player-quality");
  const qualityBtn = page.getByRole("button", { name: /画质/ });
  await qualityBtn.click();
  const qualityMenu = page.getByRole("menu", { name: "清晰度" });
  await expect(qualityMenu).toBeVisible();
  await expect(page.getByRole("menuitemradio", { name: "原画" })).toBeDisabled();
  const qBtnBox = await qualityBtn.boundingBox();
  const qMenuBox = await qualityMenu.boundingBox();
  expect(Math.abs((qMenuBox!.x + qMenuBox!.width / 2) - (qBtnBox!.x + qBtnBox!.width / 2))).toBeLessThan(24);
  await page.screenshot({ path: path.join(SHOTS_DIR, "player-quality.png") });
  await page.keyboard.press("Escape");
  await expect(qualityBtn).toBeFocused();

  // Rate menu
  await page.goto("/viewer.html?scenario=player-rate");
  const rateBtn = page.getByRole("button", { name: /倍速/ });
  await rateBtn.click();
  await expect(page.getByRole("menuitemradio")).toHaveCount(6);
  await page.screenshot({ path: path.join(SHOTS_DIR, "player-rate.png") });
  await page.getByRole("menuitemradio", { name: "1.5×" }).click();
  await expect(rateBtn).toHaveText("1.5×");
  await expect(rateBtn).toBeFocused();

  // Subtitle & Sound tabs (only 2 tabs, full-width volume slider)
  await page.goto("/viewer.html?scenario=player-subtitle-tab");
  await page.getByRole("button", { name: "字幕" }).click();
  await expect(page.getByRole("tab")).toHaveCount(2);
  await page.screenshot({ path: path.join(SHOTS_DIR, "player-subtitle-tab.png") });

  await page.goto("/viewer.html?scenario=player-sound-tab");
  await page.getByRole("button", { name: "播放设置" }).click();
  await expect(page.getByRole("radiogroup", { name: "音轨" })).toBeVisible();
  const volSlider = page.getByRole("tabpanel", { name: "声音" }).getByRole("slider", { name: "音量" });
  const volBox = await volSlider.boundingBox();
  expect(volBox!.width).toBeGreaterThan(240);
  await page.screenshot({ path: path.join(SHOTS_DIR, "player-sound-tab.png") });
  await page.keyboard.press("Escape");

  // Fullscreen toggle + Esc order + focus return
  const fsBtn = page.getByRole("button", { name: "全屏" });
  await fsBtn.click();
  const exitFsBtn = page.getByRole("button", { name: "退出全屏" });
  await expect(exitFsBtn).toBeVisible();
  await page.screenshot({ path: path.join(SHOTS_DIR, "player-fullscreen.png") });
  await page.keyboard.press("Escape");
  await expect(page.getByRole("button", { name: "全屏" })).toBeFocused();

  // Keyboard path & focus order
  await page.keyboard.press("ArrowRight");
  await expect(page.getByTestId("player-current-time")).toHaveText("0:03:23");
  await page.keyboard.press("k");
  await expect(page.getByRole("button", { name: "播放", exact: true })).toBeVisible();
  await page.keyboard.press("Tab");
  const focusedTag = await page.evaluate(() => document.activeElement?.tagName);
  expect(focusedTag).toBe("BUTTON");
});

test("failure cards (194, 195, 197, 198) and external confirm (234)", async ({ page }) => {
  await page.setViewportSize({ width: 1320, height: 860 });
  await page.emulateMedia({ reducedMotion: "reduce" });

  await page.goto("/viewer.html?scenario=player-link-expired");
  await expect(page.getByText("播放链接已失效")).toBeVisible();
  await page.screenshot({ path: path.join(SHOTS_DIR, "player-link-expired.png") });

  await page.goto("/viewer.html?scenario=player-reconnecting");
  await expect(page.getByText("正在重新连接…")).toBeVisible();
  await page.screenshot({ path: path.join(SHOTS_DIR, "player-reconnecting.png") });

  await page.goto("/viewer.html?scenario=player-quality-fallback");
  await page.getByRole("button", { name: /画质/ }).click();
  await page.getByRole("menuitemradio", { name: "原画" }).click();
  await expect(page.getByText("画质切换未成功")).toBeVisible();
  await page.screenshot({ path: path.join(SHOTS_DIR, "player-quality-fallback.png") });

  await page.goto("/viewer.html?scenario=player-subtitle-failed");
  await page.getByRole("button", { name: "字幕" }).click();
  await page.getByRole("button", { name: "选择本地字幕" }).click();
  await expect(page.getByText("无法读取所选字幕")).toBeVisible();
  await expect(page.getByRole("dialog", { name: "播放设置" })).toHaveCount(0);
  await page.screenshot({ path: path.join(SHOTS_DIR, "player-subtitle-failed.png") });

  await page.goto("/viewer.html?scenario=player-external-confirm");
  await page.getByRole("button", { name: "外部播放器" }).click();
  await expect(page.getByRole("dialog", { name: "使用外部播放器" })).toBeVisible();
  await page.screenshot({ path: path.join(SHOTS_DIR, "player-external-confirm.png") });
});

test("auto hide with fake timers hides all chrome to opacity 0 without resizing video", async ({ page }) => {
  await page.clock.install();
  await page.setViewportSize({ width: 1320, height: 860 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("/viewer.html?scenario=player-controls-hidden");

  const root = page.getByRole("main", { name: "视频播放器" });
  const surface = page.getByTestId("player-native-surface");
  const beforeBox = await surface.boundingBox();
  expect(beforeBox).toEqual({ x: 0, y: 0, width: 1320, height: 860 });

  await page.clock.runFor(2550);
  await expect(root).toHaveClass(/mp-player-root--controls-hidden/);
  await expect(root).toHaveCSS("cursor", "none");

  await expect(page.locator(".mp-player-topbar")).toHaveCSS("opacity", "0");
  await expect(page.locator(".mp-player-bottom-bar")).toHaveCSS("opacity", "0");
  await expect(page.locator(".mp-player-filmstrip-wrap")).toHaveCSS("opacity", "0");
  await expect(page.locator(".mp-viewer-side-nav--prev")).toHaveCSS("opacity", "0");
  await expect(page.locator(".mp-viewer-side-nav--next")).toHaveCSS("opacity", "0");

  const afterBox = await surface.boundingBox();
  expect(afterBox).toEqual(beforeBox);

  await page.screenshot({ path: path.join(SHOTS_DIR, "player-controls-hidden.png") });

  await page.mouse.move(400, 400);
  await expect(root).not.toHaveClass(/mp-player-root--controls-hidden/);
  await expect(page.locator(".mp-player-bottom-bar")).toHaveCSS("opacity", "1");
});

test("bottom bar volume control expands on hover, drags to change preview volume, and captures 1440/980 shots", async ({ page }) => {
  const shotsDir = "C:/Users/guany/Desktop/MyPikPak/.local/executor-logs/r97-shots";
  fs.mkdirSync(shotsDir, { recursive: true });

  for (const width of [1440, 980]) {
    await page.setViewportSize({ width, height: 720 });
    await page.goto("/viewer.html?scenario=player-landscape-playing");

    const volumeGroup = page.locator(".mp-player-volume-group");
    const volumeSlider = page.locator(".mp-player-bottom-volume-slider");
    await volumeGroup.hover();
    await expect(volumeGroup).toHaveClass(/mp-player-volume-group--expanded/);
    await expect(volumeSlider).toBeVisible();
    await expect.poll(async () => Math.round((await volumeSlider.boundingBox())?.width ?? 0)).toBe(88);

    await page.locator(".mp-player-bottom-bar").screenshot({
      path: path.join(shotsDir, `volume-expanded-${width}.png`),
    });

    if (width === 1440) {
      await expect(volumeSlider).toHaveValue("80");
      const box = await volumeSlider.boundingBox();
      expect(box).not.toBeNull();
      const startX = box!.x + box!.width * 0.8;
      const targetX = box!.x + box!.width * 0.25;
      const y = box!.y + box!.height / 2;

      await page.mouse.move(startX, y);
      await page.mouse.down();
      await page.mouse.move(targetX, y, { steps: 6 });
      await page.mouse.up();

      const afterVal = Number(await volumeSlider.inputValue());
      expect(afterVal).toBeLessThan(50);
      await page.getByRole("button", { name: "播放设置" }).click();
      await expect(page.getByRole("tabpanel", { name: "声音" }).getByRole("slider", { name: "音量" })).toHaveValue(String(afterVal));
    }
  }
});

// VWR-B21: a pointer visit to the volume slider must not pin the chrome, and the
// picture must own focus again so the playback shortcuts keep working.
test("VWR-B21 pointer volume change then idle hides chrome and keeps shortcuts", async ({ page }) => {
  const errors: string[] = [];
  page.on("pageerror", (e) => errors.push(e.message));
  page.on("console", (msg) => {
    if (msg.type() === "error") errors.push(msg.text());
  });

  for (const [width, height] of [[1440, 900], [980, 720]] as const) {
    await page.setViewportSize({ width, height });
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/viewer.html?scenario=player-landscape-playing");

    const root = page.getByRole("main", { name: "视频播放器" });
    await expect(root).toBeVisible();

    const volumeSlider = page.locator(".mp-player-bottom-volume-slider");
    await page.locator(".mp-player-volume-group").hover();
    await expect(volumeSlider).toBeVisible();
    const before = await volumeSlider.inputValue();

    const box = await volumeSlider.boundingBox();
    expect(box).not.toBeNull();
    await page.mouse.click(box!.x + box!.width * 0.3, box!.y + box!.height / 2);
    await expect(volumeSlider).not.toHaveValue(before);

    // Park the pointer over the picture and outlive the 1 200 ms idle timer.
    await page.mouse.move(Math.round(width / 2), Math.round(height * 0.45), { steps: 4 });
    await page.waitForTimeout(1_400);

    await expect(root, `chrome hides at ${width}`).toHaveClass(/mp-player-root--controls-hidden/);
    await expect(page.locator(".mp-player-bottom-bar")).toHaveCSS("opacity", "0");
    expect(
      await page.evaluate(() => document.activeElement === document.querySelector("main.mp-player-root")),
      `focus returns to the player root at ${width}`,
    ).toBe(true);

    await page.keyboard.press("Space");
    await expect(page.getByRole("button", { name: "播放", exact: true })).toBeVisible();
    await page.screenshot({ path: path.join(SHOTS_DIR, `vwr-b21-pointer-focus-${width}.png`) });
  }
  expect(errors).toEqual([]);
});

// LC-74: jsdom has no layout, so only a browser proves that the stage does not clip the card away.
test("LC-74 a failed open shows its card inside the player window", async ({ page }) => {
  const shotsDir = path.resolve(import.meta.dirname, "../../dist/playwright/lc74");
  fs.mkdirSync(shotsDir, { recursive: true });
  for (const [width, height] of [[1440, 900], [980, 720]] as const) {
    await page.setViewportSize({ width, height });
    await page.goto("/viewer.html?scenario=player-open-failed&code=unsupported_capability");
    const card = page.getByRole("alert");
    await expect(card).toContainText("播放组件缺失或已损坏，请重新安装 MyPikPak");
    await expect(card).toBeInViewport({ ratio: 1 });
    await expect(card.getByRole("button", { name: "关闭窗口" })).toBeInViewport({ ratio: 1 });
    // F3: the window bar stands above the card, so the window can be moved, minimised and closed.
    const bar = page.locator(".mp-viewer-topbar"); // a header inside main is no banner landmark
    await expect(bar).toBeInViewport({ ratio: 1 });
    await expect(bar.getByRole("button", { name: "最小化窗口" })).toBeVisible();
    const barBox = (await bar.boundingBox())!;
    const cardBox = (await card.boundingBox())!;
    expect(barBox.y).toBe(0);
    expect(barBox.width).toBe(width);
    expect(cardBox.y).toBeGreaterThanOrEqual(barBox.y + barBox.height);
    await page.screenshot({ path: path.join(shotsDir, `open-failed-${width}.png`) });
  }
});

// VWR-B22: the window bar is painted during bootstrap loading, and closing then
// cancels the pending open (no later start) instead of waiting for playback.
test("VWR-B22 loading window bar, close during bootstrap, no later start", async ({ page }) => {
  const shotsDir = path.resolve(import.meta.dirname, "../../dist/playwright/vwr-b22");
  fs.mkdirSync(shotsDir, { recursive: true });
  const errors: string[] = [];
  page.on("pageerror", (e) => errors.push(e.message));
  page.on("console", (msg) => {
    if (msg.type() === "error") errors.push(msg.text());
  });

  for (const [width, height] of [[1440, 900], [980, 720]] as const) {
    await page.setViewportSize({ width, height });
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/viewer.html?scenario=player-bootstrap-loading&name=展览记录_1.mp4");

    const signals = page.getByTestId("preview-bootstrap-signals");
    const topbar = page.locator(".mp-player-topbar");
    const closeBtn = page.getByRole("button", { name: "关闭窗口" });

    // VWR-B22a: bootstrap is still pending, the bar and its buttons are already there.
    await expect(page.getByRole("status", { name: "正在加载" })).toBeVisible();
    await expect(topbar).toBeVisible();
    await expect(topbar).toContainText("展览记录_1.mp4");
    await expect(closeBtn).toBeVisible();
    await expect(page.getByRole("button", { name: "最小化窗口" })).toBeVisible();
    // VWR-B22-R3: the actions area matches PlayerPage; the ⋯ button is present
    // but disabled until bootstrap hands out the capabilities.
    await expect(page.getByRole("button", { name: "更多操作" })).toBeVisible();
    await expect(page.getByRole("button", { name: "更多操作" })).toBeDisabled();
    await page.screenshot({ path: path.join(shotsDir, `loading-frame-${width}.png`) });

    // VWR-B22c: the loading bar sits exactly where PlayerPage paints its bar.
    const loadingBox = await topbar.boundingBox();
    expect(loadingBox).not.toBeNull();
    const actionsLabels = (bar: typeof topbar) =>
      bar
        .locator(".mp-viewer-topbar-actions button")
        .evaluateAll((btns) => btns.map((btn) => btn.getAttribute("aria-label")));
    const loadingActions = await actionsLabels(topbar);

    await closeBtn.click();
    await expect(signals).toHaveAttribute("data-close-requested", "1");

    // VWR-B22b-R4: a repeat close request is idempotent.
    await closeBtn.click();
    await expect(signals).toHaveAttribute("data-close-requested", "1");

    // VWR-B22b-R6: the held bootstrap is released only now; its late result
    // must not start anything for the cancelled attempt.
    const readyAfterClose = await signals.getAttribute("data-stage-ready");
    await page.evaluate(() => {
      window.__releaseBootstrapProbe = true;
    });
    await page.waitForTimeout(500);
    await expect(page.getByTestId("player-native-surface")).toHaveCount(0);
    await expect(page.getByRole("main", { name: "视频播放器" })).toHaveCount(0);
    await expect(page.getByRole("status", { name: "正在加载" })).toBeVisible();
    await expect(signals).toHaveAttribute("data-stage-ready", readyAfterClose ?? "0");

    await page.goto("/viewer.html?scenario=player-landscape-playing");
    const playingTopbar = page.locator(".mp-player-topbar");
    const playerBox = await playingTopbar.boundingBox();
    expect(playerBox, `top bar position at ${width}`).toEqual(loadingBox);
    // VWR-B22-R3: same actions-area buttons (count and labels) as the bar had while loading.
    const playingActions = await actionsLabels(playingTopbar);
    expect(playingActions).toEqual(loadingActions);
    expect(playingActions).toContain("更多操作");
    await page.screenshot({ path: path.join(shotsDir, `handoff-frame-${width}.png`) });
  }
  expect(errors).toEqual([]);
});

test("clicking the video surface toggles playback", async ({ page }) => {
  await page.setViewportSize({ width: 1320, height: 860 });
  await page.goto("/viewer.html?scenario=player-landscape-playing");
  await expect(page.getByRole("button", { name: "暂停", exact: true })).toBeVisible();

  await page.mouse.click(660, 400);
  await expect(page.getByRole("button", { name: "播放", exact: true })).toBeVisible();

  await page.mouse.click(660, 400);
  await expect(page.getByRole("button", { name: "暂停", exact: true })).toBeVisible();
});
