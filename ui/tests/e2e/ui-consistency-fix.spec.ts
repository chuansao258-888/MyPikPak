import { expect, test, type Page } from "@playwright/test";
import { openM4, trashNav } from "./m4-helpers";

async function signIn(page: Page, query: string) {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto(`/?scenario=${query}&chrome=hidden&delayMs=0`);
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
}

async function capture(page: Page, name: string) {
  const dir = process.env.UI_FIX_CAPTURE_DIR;
  if (dir) await page.screenshot({ path: `${dir}/${name}` });
}

test("shares list mirrors the files LIST visual language", async ({ page }) => {
  await signIn(page, "share-lifecycle&shareMode=");
  await page.getByRole("navigation").getByRole("button", { name: "我的分享", exact: true }).click();
  const table = page.getByRole("table", { name: "分享列表" });
  await expect(table.getByRole("row").nth(1)).toBeVisible();

  const geometry = await page.evaluate(() => {
    const cs = (selector: string) => getComputedStyle(document.querySelector<HTMLElement>(selector)!);
    const box = (selector: string) => document.querySelector<HTMLElement>(selector)!.getBoundingClientRect();
    const header = cs(".mp-share-table th");
    const cell = cs(".mp-share-table td");
    const row = cs(".mp-share-table tbody tr");
    const name = cs(".mp-share-row-name .mp-file-row-name");
    const secondary = cs(".mp-share-row-name .mp-file-row-secondary");
    const contentBox = (el: HTMLElement) => {
      const range = document.createRange();
      range.selectNodeContents(el);
      const rect = range.getBoundingClientRect();
      return { left: rect.left, right: rect.right, center: (rect.left + rect.right) / 2 };
    };
    const alignedColumns = [2, 3, 4, 5, 6, 7].map((index) => {
      const headerCell = document.querySelector<HTMLElement>(`.mp-share-table thead th:nth-child(${index})`)!;
      const bodyCell = document.querySelector<HTMLElement>(`.mp-share-table tbody tr:first-child td:nth-child(${index})`)!;
      const headerStyle = getComputedStyle(headerCell);
      const bodyStyle = getComputedStyle(bodyCell);
      return {
        index,
        headerContent: contentBox(headerCell),
        bodyContent: contentBox(bodyCell),
        headerAlign: headerStyle.textAlign,
        bodyAlign: bodyStyle.textAlign,
      };
    });
    const viewsCell = document.querySelector<HTMLElement>(".mp-share-table tbody tr:first-child td:nth-child(2)")!;
    const viewsCenterOffset = contentBox(viewsCell).center - (viewsCell.getBoundingClientRect().left + parseFloat(getComputedStyle(viewsCell).paddingLeft));
    return {
      headerHeight: box(".mp-share-table thead tr").height,
      headerFontSize: header.fontSize,
      headerColor: header.color,
      rowHeight: box(".mp-share-table tbody tr:nth-child(1)").height,
      cellFontSize: cell.fontSize,
      separator: row.backgroundImage,
      wrapRadius: cs(".mp-share-table-wrap").borderRadius,
      tile: box(".mp-share-row-name-cell .mp-selection-tile .mp-type-tile"),
      nameFontSize: name.fontSize,
      secondaryFontSize: secondary.fontSize,
      rowPaddingLeft: box(".mp-share-row-name-cell").left - box(".mp-share-table tbody tr").left,
      alignedColumns,
      viewsCenterOffset,
    };
  });

  // Header: same 36px / 13px / ink-subtle as .mp-list-header (file-list.css).
  expect(Math.abs(geometry.headerHeight - 36)).toBeLessThanOrEqual(1);
  expect(geometry.headerFontSize).toBe("13px");
  expect(geometry.headerColor).toBe("rgb(89, 89, 89)");
  // Rows: same 56px height, 14px cells, 16px side insets like .mp-file-row (CONS-R12 supersedes SHR-UI-R8's 30px).
  expect(Math.abs(geometry.rowHeight - 56)).toBeLessThanOrEqual(2);
  expect(geometry.cellFontSize).toBe("14px");
  expect(Math.abs(geometry.rowPaddingLeft - 16)).toBeLessThanOrEqual(1);
  expect(geometry.separator).toContain("linear-gradient");
  // Panel surface mirrors .mp-list-panel (24px radius); name cell = tile + name + secondary.
  expect(geometry.wrapRadius).toBe("24px");
  expect(Math.round(geometry.tile.width)).toBe(30);
  expect(Math.round(geometry.tile.height)).toBe(30);
  expect(geometry.nameFontSize).toBe("14px");
  expect(geometry.secondaryFontSize).toBe("12px");
  for (const column of geometry.alignedColumns) {
    expect(column.headerAlign, `header column ${column.index}`).toBe(column.bodyAlign);
    const h = column.headerContent; const c = column.bodyContent;
    const delta = column.headerAlign === "center" ? Math.abs(h.center - c.center)
      : column.headerAlign === "right" ? Math.abs(h.right - c.right) : Math.abs(h.left - c.left);
    expect(delta, `column ${column.index}`).toBeLessThanOrEqual(2);
  }
  expect(geometry.viewsCenterOffset).toBeGreaterThan(4);
  await expect(table.locator(".mp-share-status").first().getByRole("button")).toHaveCount(0);

  // Hover / selected match .mp-file-row colors; selection goes through the SHR-UI-R6 circle.
  const row = table.getByRole("row").nth(2);
  await row.hover();
  await expect.poll(() => row.evaluate((node) => getComputedStyle(node).backgroundColor)).toBe("rgba(15, 23, 42, 0.04)");
  await row.getByRole("checkbox").click();
  await page.mouse.move(5, 5);
  await expect.poll(() => row.evaluate((node) => getComputedStyle(node).backgroundColor)).toBe("rgba(0, 122, 255, 0.1)");
});

test("upload menu keeps hints inside the fixed menu without changing window scroll height", async ({ page }) => {
  await signIn(page, "m5a-uploads");
  const scrollHeightBefore = await page.evaluate(() => document.documentElement.scrollHeight);
  await page.getByRole("button", { name: "上传", exact: true }).click();
  const menu = page.getByRole("menu", { name: "本地上传" });
  await expect(menu).toBeVisible();
  const item = menu.getByRole("menuitem", { name: "上传文件", exact: true });
  await expect(item).toBeFocused();

  const geometry = await page.evaluate(() => {
    const itemEl = document.querySelector<HTMLElement>('.mp-upload-menu [role="menuitem"]')!;
    const cs = getComputedStyle(itemEl);
    const icon = itemEl.querySelector("svg")!.getBoundingClientRect();
    const heading = document.querySelector<HTMLElement>(".mp-upload-menu .mp-sort-heading")!;
    const headingCs = getComputedStyle(heading);
    return {
      height: itemEl.getBoundingClientRect().height,
      fontSize: cs.fontSize,
      radius: cs.borderRadius,
      padding: cs.padding,
      iconWidth: icon.width,
      headingFontSize: headingCs.fontSize,
      headingWeight: headingCs.fontWeight,
      headingLineHeight: headingCs.lineHeight,
      hasSmall: itemEl.querySelector("small") !== null,
    };
  });

  // Shared menu item geometry: 32px / 13px label / icon 16 / 0 10px / radius 8px.
  expect(Math.round(geometry.height)).toBe(32);
  expect(geometry.fontSize).toBe("13px");
  expect(geometry.radius).toBe("8px");
  expect(geometry.padding).toBe("0px 10px");
  expect(Math.round(geometry.iconWidth)).toBe(16);
  // Heading styled like the sort popover heading.
  expect(geometry.headingFontSize).toBe("12px");
  expect(geometry.headingWeight).toBe("600");
  expect(geometry.headingLineHeight).toBe("22px");
  expect(geometry.hasSmall).toBe(false);

  expect(await page.evaluate(() => document.documentElement.scrollHeight)).toBe(scrollHeightBefore);
  expect(await page.evaluate(() => window.innerWidth - document.documentElement.clientWidth)).toBe(0);

  // Hints live in visually-hidden aria-describedby text within the menu portal.
  const hintId = (await item.getAttribute("aria-describedby"))!;
  expect(hintId).toBe("upload-hint-files");
  const hint = page.locator(`#${hintId}`);
  await expect(hint).toHaveText("选择本地文件上传");
  // mp-sr-only: visually hidden (1x1, clipped) but exposed to assistive tech.
  const hidden = await hint.evaluate((node) => {
    const cs = getComputedStyle(node);
    return { width: cs.width, height: cs.height, clipPath: cs.clipPath, position: cs.position };
  });
  expect(hidden).toEqual({ width: "1px", height: "1px", clipPath: "inset(50%)", position: "absolute" });
  expect(await menu.evaluate((node, id) => node.contains(document.getElementById(id)), hintId)).toBe(true);

  // Hover uses the accent tint.
  await item.hover();
  await expect.poll(() => item.evaluate((node) => getComputedStyle(node).backgroundColor)).toBe("rgba(0, 122, 255, 0.12)");

  // Keyboard behavior unchanged: picking still fires the mode.
  await page.keyboard.press("ArrowDown");
  await expect(menu.getByRole("menuitem", { name: "上传文件夹", exact: true })).toBeFocused();
});

test("trash tools share the title row and retain the specified geometry", async ({ page }) => {
  await openM4(page);
  await trashNav(page).click();
  const tools = page.locator(".mp-trash-header-tools");
  await expect(tools).toBeVisible();
  const geometry = await tools.evaluate((node) => {
    const row = node.closest<HTMLElement>(".mp-content-title-row")!;
    const title = row.querySelector<HTMLElement>(".mp-page-title")!.getBoundingClientRect();
    const refresh = node.querySelector<HTMLElement>(".mp-trash-refresh")!.getBoundingClientRect();
    // TOP-R1 / TOP-R2b (DESIGN-PREF-44, TOP-PR-6): 清空回收站 left the tools cluster and became
    // the title row's page-level action, 36 px like the selection summary, between tools and summary.
    const empty = row.querySelector<HTMLElement>(".mp-header-actions .mp-header-action")!.getBoundingClientRect();
    const count = node.querySelector<HTMLElement>(".mp-trash-count")!.getBoundingClientRect();
    const panel = document.querySelector<HTMLElement>(".mp-list-panel")!.getBoundingClientRect();
    return { centers: [title, refresh, empty].map((box) => box.y + box.height / 2), heights: { refresh: refresh.height, empty: empty.height }, gap: panel.top - Math.max(refresh.bottom, empty.bottom), countHeight: count.height };
  });
  expect(Math.abs(geometry.centers[0]! - geometry.centers[1]!)).toBeLessThanOrEqual(2);
  expect(Math.abs(geometry.centers[0]! - geometry.centers[2]!)).toBeLessThanOrEqual(2);
  expect(Math.abs(geometry.heights.refresh - 28)).toBeLessThanOrEqual(1); // CONS-R9: refresh is the shared sm IconButton
  expect(Math.abs(geometry.heights.empty - 36)).toBeLessThanOrEqual(1);
  expect(geometry.gap).toBeGreaterThanOrEqual(12);
  if (process.env.ROUND5_CAPTURE === "1") {
    await expect.poll(() => page.evaluate(() => document.getAnimations().every((a) => a.playState === "finished" || a.playState === "idle"))).toBe(true);
    await capture(page, "round5-trash.png");
  }
});

test("share headers and first-row cells have matching declared alignment", async ({ page }) => {
  await signIn(page, "share-lifecycle&shareMode=");
  await page.getByRole("navigation").getByRole("button", { name: "我的分享", exact: true }).click();
  await expect(page.getByRole("table", { name: "分享列表" }).getByRole("row").nth(1)).toBeVisible();
  await expect.poll(() => page.evaluate(() => document.getAnimations().every((a) => a.playState === "finished" || a.playState === "idle"))).toBe(true);
  const { deltas, viewsCenterOffset, navTopDelta } = await page.getByRole("table", { name: "分享列表" }).evaluate((table) => {
    const contentBox = (el: HTMLElement) => {
      const range = document.createRange();
      range.selectNodeContents(el);
      const rect = range.getBoundingClientRect();
      return { left: rect.left, right: rect.right, center: (rect.left + rect.right) / 2 };
    };
    const headers = Array.from(table.querySelectorAll<HTMLTableCellElement>("th")).slice(0, 7);
    const cells = Array.from(table.querySelectorAll<HTMLTableCellElement>("tbody tr:first-child td")).slice(0, 7);
    const deltas = headers.map((header, index) => {
      const cell = cells[index]!;
      const h = contentBox(header);
      const c = contentBox(cell);
      const align = getComputedStyle(header).textAlign;
      return align === "center" ? Math.abs(h.center - c.center) : align === "right" ? Math.abs(h.right - c.right) : Math.abs(h.left - c.left);
    });
    const viewsCell = cells[2]!;
    const viewsCenterOffset = contentBox(viewsCell).center - (viewsCell.getBoundingClientRect().left + parseFloat(getComputedStyle(viewsCell).paddingLeft));
    const indicator = document.querySelector<HTMLElement>(".mp-sidebar .mp-nav-indicator")!.getBoundingClientRect();
    const activeItem = document.querySelector<HTMLElement>(".mp-sidebar [aria-current]")!.getBoundingClientRect();
    return { deltas, viewsCenterOffset, navTopDelta: Math.abs(indicator.top - activeItem.top) };
  });
  expect(deltas.every((delta) => delta <= 2)).toBe(true);
  expect(viewsCenterOffset).toBeGreaterThan(4);
  expect(navTopDelta).toBeLessThanOrEqual(1);
  await expect(page.locator(".mp-share-status").first().getByRole("button")).toHaveCount(0);
  if (process.env.ROUND5_CAPTURE === "1") await capture(page, "round5-shares.png");
});

test("account card has one separator and routes card and gear independently", async ({ page }) => {
  await signIn(page, "m7b");
  const sidebar = page.locator(".mp-sidebar");
  await expect(sidebar.locator(".mp-sidebar-account")).toHaveCount(1);
  await expect(sidebar.locator(".mp-sidebar-account")).toHaveCSS("border-top-width", "1px");
  await sidebar.getByRole("button", { name: /账号与存储空间/ }).click();
  await expect(page.getByRole("dialog", { name: "账号与安全" })).toBeVisible();
  await page.getByRole("dialog", { name: "账号与安全" }).getByRole("button", { name: "关闭" }).click();
  await sidebar.getByRole("button", { name: "设置" }).click();
  await expect(page.getByRole("dialog", { name: "设置" })).toBeVisible();
  if (process.env.ROUND5_CAPTURE === "1") {
    await page.getByRole("dialog", { name: "设置" }).getByRole("button", { name: "关闭" }).click();
    await expect.poll(() => page.evaluate(() => document.getAnimations().every((a) => a.playState === "finished" || a.playState === "idle"))).toBe(true);
    await capture(page, "round5-sidebar.png");
  }
});

test("page-level empty states keep their active chip rows clickable", async ({ page }) => {
  // 1-chip-row page: files load failure.
  await signIn(page, "root-fail-once");
  await expect(page.locator(".mp-empty-state")).toBeVisible();
  expect(await page.locator(".mp-filter-chips").count()).toBe(1);
  await expect(page.locator(".mp-empty-icon")).toBeVisible();

  // Upload queue scope is now in the title-row segment, leaving one status-chip row.
  await signIn(page, "m5a-uploads");
  await page.getByRole("navigation").getByRole("button", { name: "传输", exact: true }).click();
  await page.getByRole("button", { name: "本地上传", exact: true }).click();
  await expect(page.getByText("暂无上传任务", { exact: true })).toBeVisible();
  // BRW-B18: Files stays mounted (hidden) under Transfers, so count only the visible chip rows.
  expect(await page.locator(".mp-filter-chips:visible").count()).toBe(1);
  await expect(page.locator(".mp-empty-icon")).toBeVisible();

  // The overlay must not block the chips that stay in flow on top of the canvas.
  const chip = page.getByRole("button", { name: "已完成", exact: true });
  await chip.click();
  await expect(chip).toHaveAttribute("aria-pressed", "true");
});

test("settings category switch runs the shared 200ms view-switch entrance on the content slot", async ({ page }) => {
  await page.addInitScript(() => {
    const log: { cls: string; duration: unknown; keyframes: string }[] = [];
    (window as unknown as { __fadeLog: typeof log }).__fadeLog = log;
    const original = Element.prototype.animate;
    Element.prototype.animate = function (keyframes, options) {
      log.push({
        cls: String((this as HTMLElement).className ?? ""),
        duration: (options as KeyframeAnimationOptions | undefined)?.duration,
        keyframes: JSON.stringify(keyframes),
      });
      return original.call(this, keyframes as Keyframe[], options as KeyframeAnimationOptions);
    };
  });
  await signIn(page, "m7b");
  await page.getByRole("button", { name: "设置" }).click();
  const dialog = page.getByRole("dialog", { name: "设置" });
  await expect(dialog).toBeVisible();
  const initialCount = await page.evaluate(() => (window as unknown as { __fadeLog: { cls: string }[] })
    .__fadeLog.filter((entry) => entry.cls.includes("mp-settings-scroll")).length);

  await dialog.getByRole("button", { name: "外观" }).click();
  await expect(dialog.locator(".mp-settings-category-heading")).toHaveText("外观");
  const fades = await page.evaluate(() => (window as unknown as { __fadeLog: { cls: string; duration: number; keyframes: string }[] })
    .__fadeLog.filter((entry) => entry.cls.includes("mp-settings-scroll")));
  expect(fades.length).toBe(initialCount + 1);
  expect(fades.at(-1)!.duration).toBe(200);
  expect(fades.at(-1)!.keyframes).toContain('"opacity":0');
  expect(fades.at(-1)!.keyframes).toContain('"opacity":1');

  // Rapid second switch continues through the same interruptible helper.
  await dialog.getByRole("button", { name: "传输" }).click();
  const second = await page.evaluate(() => (window as unknown as { __fadeLog: { cls: string }[] })
    .__fadeLog.filter((entry) => entry.cls.includes("mp-settings-scroll")).length);
  expect(second).toBe(initialCount + 2);
});

test("settings category fade respects reduced motion like AppShell", async ({ page }) => {
  await page.addInitScript(() => {
    const log: { cls: string; duration: unknown }[] = [];
    (window as unknown as { __fadeLog: typeof log }).__fadeLog = log;
    const original = Element.prototype.animate;
    Element.prototype.animate = function (keyframes, options) {
      log.push({ cls: String((this as HTMLElement).className ?? ""), duration: (options as KeyframeAnimationOptions | undefined)?.duration });
      return original.call(this, keyframes as Keyframe[], options as KeyframeAnimationOptions);
    };
  });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await signIn(page, "m7b");
  await page.getByRole("button", { name: "设置" }).click();
  const dialog = page.getByRole("dialog", { name: "设置" });
  await expect(dialog).toBeVisible();
  await dialog.getByRole("button", { name: "外观" }).click();
  await expect.poll(async () => page.evaluate(() => (window as unknown as { __fadeLog: { cls: string; duration: number }[] })
    .__fadeLog.filter((entry) => entry.cls.includes("mp-settings-scroll")).at(-1)?.duration)).toBe(120);
});

test("settings category switch uses the shared M-04 selection plate and interrupts rapid switches", async ({ page }) => {
  await page.addInitScript(() => {
    const log: { cls: string; duration: unknown; easing: unknown; keyframes: string }[] = [];
    (window as unknown as { __indicatorLog: typeof log }).__indicatorLog = log;
    const original = Element.prototype.animate;
    Element.prototype.animate = function (keyframes, options) {
      log.push({
        cls: String((this as HTMLElement).className ?? ""),
        duration: (options as KeyframeAnimationOptions | undefined)?.duration,
        easing: (options as KeyframeAnimationOptions | undefined)?.easing,
        keyframes: JSON.stringify(keyframes),
      });
      return original.call(this, keyframes as Keyframe[], options as KeyframeAnimationOptions);
    };
  });
  await signIn(page, "m7b");
  await page.getByRole("button", { name: "设置" }).click();
  const dialog = page.getByRole("dialog", { name: "设置" });
  const plate = dialog.locator(".mp-nav-indicator");
  await expect(plate).toHaveCount(1);
  await expect(plate).toHaveAttribute("aria-hidden", "true");
  await expect(dialog.getByRole("button", { name: "基本" })).toHaveAttribute("aria-current", "true");

  await dialog.getByRole("button", { name: "外观" }).click();
  if (process.env.UI_FIX_CAPTURE === "1") {
    await page.evaluate(() => {
      const animation = document.querySelector<HTMLElement>(".mp-settings-nav-indicator")?.getAnimations()[0];
      animation?.pause();
      if (animation) animation.currentTime = 150;
    });
    await capture(page, "round4-settings-nav-mid-slide.png");
    await page.evaluate(() => document.querySelector<HTMLElement>(".mp-settings-nav-indicator")?.getAnimations()[0]?.play());
  }
  const first = await page.evaluate(() => (window as unknown as { __indicatorLog: { cls: string; duration: number; easing: string; keyframes: string }[] })
    .__indicatorLog.filter((entry) => entry.cls.includes("mp-settings-nav-indicator")));
  expect(first).toHaveLength(1);
  expect(first[0]!.duration).toBe(300);
  expect(first[0]!.easing).toContain("linear(");
  expect(first[0]!.keyframes).toContain("translateY");
  await expect(dialog.getByRole("button", { name: "外观" })).toHaveAttribute("aria-current", "true");

  await dialog.getByRole("button", { name: "传输" }).click();
  if (process.env.UI_FIX_CAPTURE === "1") {
    await page.evaluate(() => {
      const animation = document.querySelector<HTMLElement>(".mp-settings-nav-indicator")?.getAnimations()[0];
      animation?.pause();
      if (animation) animation.currentTime = 150;
    });
    await capture(page, "round4-settings-nav-rapid-mid-slide.png");
  }
  const rapid = await page.evaluate(() => (window as unknown as { __indicatorLog: { cls: string }[] })
    .__indicatorLog.filter((entry) => entry.cls.includes("mp-settings-nav-indicator")).length);
  expect(rapid).toBe(2);
  await expect(dialog.getByRole("button", { name: "传输" })).toHaveAttribute("aria-current", "true");
});

test("settings selection plate skips transform animation with reduced motion", async ({ page }) => {
  await page.addInitScript(() => {
    const log: { cls: string; duration: unknown }[] = [];
    (window as unknown as { __indicatorLog: typeof log }).__indicatorLog = log;
    const original = Element.prototype.animate;
    Element.prototype.animate = function (keyframes, options) {
      log.push({ cls: String((this as HTMLElement).className ?? ""), duration: (options as KeyframeAnimationOptions | undefined)?.duration });
      return original.call(this, keyframes as Keyframe[], options as KeyframeAnimationOptions);
    };
  });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await signIn(page, "m7b");
  await page.getByRole("button", { name: "设置" }).click();
  const dialog = page.getByRole("dialog", { name: "设置" });
  await dialog.getByRole("button", { name: "外观" }).click();
  const indicatorAnimations = await page.evaluate(() => (window as unknown as { __indicatorLog: { cls: string; duration: number }[] })
    .__indicatorLog.filter((entry) => entry.cls.includes("mp-settings-nav-indicator")));
  expect(indicatorAnimations).toHaveLength(0);
  await expect(dialog.locator(".mp-nav-indicator")).toHaveCSS("opacity", "1");
});

test("MO-FIX-1 keeps sidebar and settings selection plates running after 30 ms at wide and compact widths", async ({ page }) => {
  for (const width of [1440, 980]) {
    await signIn(page, "m7b");
    await page.setViewportSize({ width, height: 900 });
    await page.emulateMedia({ reducedMotion: "no-preference" });

    const sidebarIndicator = page.locator(".mp-sidebar .mp-nav-indicator");
    await page.getByRole("navigation", { name: "主导航" }).getByRole("button", { name: "我的分享", exact: true }).click();
    await page.waitForTimeout(30);
    const sidebarAnimation = await sidebarIndicator.evaluate((element) => element.getAnimations()
      .map((animation) => ({ duration: animation.effect?.getTiming().duration, playState: animation.playState }))
      .find((animation) => animation.duration === 300 && animation.playState === "running"));
    expect(sidebarAnimation, `sidebar at ${width}px`).toEqual({ duration: 300, playState: "running" });

    if (width === 980) await page.setViewportSize({ width: 1440, height: 900 });
    await page.getByRole("button", { name: "设置" }).click();
    const dialog = page.getByRole("dialog", { name: "设置" });
    await expect(dialog).toBeVisible();
    if (width === 980) await page.setViewportSize({ width, height: 900 });
    const settingsIndicator = dialog.locator(".mp-nav-indicator");
    await dialog.getByRole("button", { name: "外观" }).click();
    await page.waitForTimeout(30);
    const settingsAnimation = await settingsIndicator.evaluate((element) => element.getAnimations()
      .map((animation) => ({ duration: animation.effect?.getTiming().duration, playState: animation.playState }))
      .find((animation) => animation.duration === 300 && animation.playState === "running"));
    expect(settingsAnimation, `settings at ${width}px`).toEqual({ duration: 300, playState: "running" });

    await dialog.getByRole("button", { name: "关闭" }).click();
  }
});
