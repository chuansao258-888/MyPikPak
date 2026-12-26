// Round 015 UI pass 6: visual rulings with screenshots at 1440x900 and 980x720.
import fs from "node:fs";
import path from "node:path";
import { expect, test, type Page } from "@playwright/test";
import { openLibraryImport } from "./helpers/library";

const SHOTS_DIR = path.resolve(import.meta.dirname, "../../../.local/runs/lc15/shots-r6");
test.use({ launchOptions: { ignoreDefaultArgs: ["--hide-scrollbars"] } });
test.beforeAll(() => { fs.mkdirSync(SHOTS_DIR, { recursive: true }); });

async function signIn(page: Page, width: number, scenario: string, extra = "") {
  await page.setViewportSize({ width, height: width === 980 ? 720 : 900 });
  await page.clock.setFixedTime(new Date("2026-11-22T20:00:00+08:00"));
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto(`/?scenario=${scenario}&chrome=hidden&delayMs=0${extra}`, { timeout: 15_000 });
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
}

async function openLibrarySeeds(page: Page, width: number) {
  await signIn(page, width, "library");
  await page.getByRole("button", { name: "影库", exact: true }).click();
  await expect(page.getByTestId("library-content-panel")).toBeVisible();
  await openLibraryImport(page, width);
  const dialog = page.getByRole("dialog", { name: "导入到影库" });
  for (const name of ["A", "B"]) await dialog.getByRole("button", { name: `选择 影库示例 ${name}` }).click();
  await dialog.getByRole("button", { name: "导入", exact: true }).click();
  await expect(page.locator(".mp-work-poster-wall button.mp-work-poster").first()).toBeVisible();
}

async function assertDialogMetrics(page: Page, shotName?: string) {
  const dialog = page.getByRole("dialog").last();
  await expect(dialog).toBeVisible();
  await page.waitForTimeout(80);
  const metrics = await dialog.evaluate((panel) => {
    const body = panel.querySelector<HTMLElement>(".mp-dialog-body");
    const header = panel.querySelector<HTMLElement>(".mp-dialog-header");
    const footer = panel.querySelector<HTMLElement>(".mp-dialog-footer");
    const style = (node: Element | null) => (node ? getComputedStyle(node) : null);
    const bodyStyle = style(body);
    const panelStyle = style(panel);
    const rect = panel.getBoundingClientRect();
    return {
      width: rect.width,
      innerWidth: panel.clientWidth,
      headerWidth: header?.getBoundingClientRect().width ?? null,
      footerWidth: footer?.getBoundingClientRect().width ?? null,
      headerBorder: style(header)?.borderBottomWidth ?? null,
      footerBorder: style(footer)?.borderTopWidth ?? null,
      paddingTop: bodyStyle?.paddingTop ?? null,
      paddingRight: bodyStyle?.paddingRight ?? null,
      paddingBottom: bodyStyle?.paddingBottom ?? null,
      paddingLeft: bodyStyle?.paddingLeft ?? null,
      bodyBg: bodyStyle?.backgroundColor ?? null,
      headerBg: style(header)?.backgroundColor ?? null,
      footerBg: style(footer)?.backgroundColor ?? null,
      panelBg: panelStyle?.backgroundColor ?? null,
      bodyPresent: Boolean(body),
    };
  });
  expect(metrics.bodyPresent, "dialog body present").toBe(true);
  expect(metrics.width, "dialog minimum width").toBeGreaterThanOrEqual(360);
  // UI-33 addition: dividers span the full panel width (one divider width for all dialogs).
  expect(Math.abs((metrics.headerWidth ?? 0) - metrics.innerWidth)).toBeLessThanOrEqual(1);
  expect(Math.abs((metrics.footerWidth ?? 0) - metrics.innerWidth)).toBeLessThanOrEqual(1);
  expect(metrics.headerBorder).toBe(metrics.footerBorder);
  expect(metrics.paddingTop).toBe("16px");
  expect(metrics.paddingRight).toBe("20px");
  expect(metrics.paddingBottom).toBe("18px");
  expect(metrics.paddingLeft).toBe("20px");
  // One material over head, body and foot: the panel carries it, the slots stay transparent.
  expect(metrics.bodyBg).toBe("rgba(0, 0, 0, 0)");
  expect(metrics.headerBg).toBe("rgba(0, 0, 0, 0)");
  expect(metrics.footerBg).toBe("rgba(0, 0, 0, 0)");
  expect(metrics.panelBg).not.toBe("rgba(0, 0, 0, 0)");
  if (shotName) await page.screenshot({ path: path.join(SHOTS_DIR, shotName) });
}

for (const width of [1440, 980] as const) {
  test(`UI-19/21/26/31/37 library panel, scrollbar, tree and drawer at ${width}`, async ({ page }) => {
    test.setTimeout(120_000);
    await openLibrarySeeds(page, width);
    const pageLocator = page.locator(".mp-library-panel");
    await expect(pageLocator).toBeVisible();
    // UI-19: the library scroll container keeps the one shared app scrollbar (no native thin width).
    const scrollStyle = await pageLocator.evaluate((node) => {
      const style = getComputedStyle(node);
      return { overflowY: style.overflowY, scrollbarWidth: style.scrollbarWidth };
    });
    expect(scrollStyle.overflowY).toBe("auto");
    expect(scrollStyle.scrollbarWidth).not.toBe("thin");
    await page.screenshot({ path: path.join(SHOTS_DIR, `ui19-library-scrollbar-${width}.png`) });

    // UI-31: one panel height for every segment.
    const bottoms: Record<string, number> = {};
    for (const segment of ["作品", "演员", "系列", "厂商", "标签", "片单"]) {
      await page.locator(".mp-library-sticky .mp-segmented").getByRole("button", { name: segment, exact: true }).click();
      await page.waitForTimeout(60);
      const box = await pageLocator.boundingBox();
      expect(box, `library panel box on ${segment}`).not.toBeNull();
      bottoms[segment] = box!.y + box!.height;
    }
    for (const [segment, bottom] of Object.entries(bottoms)) {
      expect(Math.abs(bottom - bottoms["作品"]!), `panel bottom on ${segment} vs 作品`).toBeLessThanOrEqual(1);
    }

    // UI-21: keyboard focus ring on a card follows the rounded frame.
    await page.locator(".mp-library-sticky .mp-segmented").getByRole("button", { name: "作品", exact: true }).click();
    const firstCard = page.locator(".mp-work-poster-card").first();
    // Reach the wall with the keyboard so :focus-visible draws the ring.
    for (let step = 0; step < 40; step += 1) {
      const onCard = await page.evaluate(() => document.activeElement?.classList.contains("mp-work-poster-card") ?? false);
      if (onCard) break;
      await page.keyboard.press("Tab");
    }
    expect(await page.evaluate(() => document.activeElement?.classList.contains("mp-work-poster-card") ?? false)).toBe(true);
    const cardFocus = await firstCard.evaluate((node) => ({
      outline: getComputedStyle(node).outlineStyle,
      ringRadius: getComputedStyle(node, "::before").borderRadius,
    }));
    expect(cardFocus.outline).toBe("none");
    expect(cardFocus.ringRadius).not.toBe("0px");
    await page.screenshot({ path: path.join(SHOTS_DIR, `ui21-focus-card-${width}.png`) });

    // UI-32: the entity counts once; the found count appears only while the search filters.
    await page.locator(".mp-library-sticky .mp-segmented").getByRole("button", { name: "标签", exact: true }).click();
    const tagRow = page.locator(".mp-lib-tag-row").first();
    await expect(tagRow).toBeVisible();
    const tagName = (await tagRow.locator(".mp-lib-tag-row-name").textContent())?.trim() ?? "";
    expect(await page.getByText(/共 \d+ 项/).count()).toBe(0);
    await page.screenshot({ path: path.join(SHOTS_DIR, `ui32-entity-count-${width}.png`) });
    const entitySearch = page.locator(".mp-library-entity-search:visible").first();
    await entitySearch.fill(tagName.slice(0, Math.min(2, tagName.length)));
    await expect(page.getByText(/找到 \d+ 项/)).toBeVisible();
    await page.screenshot({ path: path.join(SHOTS_DIR, `ui32-entity-filtered-${width}.png`) });
    await entitySearch.fill("");
    await expect(page.getByText(/找到 \d+ 项/)).toHaveCount(0);

    // UI-26: flat root lists need no disclosure column; the row owns the single highlight.
    await page.locator(".mp-library-sticky .mp-segmented").getByRole("button", { name: "片单", exact: true }).click();
    if (width <= 1024) await page.getByRole("button", { name: "显示片单树（Ctrl+Shift+B）" }).click();
    const tree = page.getByRole("region", { name: "片单树" });
    await expect(tree).toBeVisible();
    for (const name of ["片单甲", "片单乙"]) {
      await tree.getByRole("button", { name: "新建片单", exact: true }).click();
      const input = tree.locator(".mp-collection-inline-form input");
      await input.fill(name);
      await input.press("Enter");
      await expect(tree.getByRole("treeitem", { name, exact: true })).toBeVisible();
    }
    expect(await tree.locator(".mp-collection-disclosure-spacer").count()).toBe(0);
    await tree.getByRole("treeitem", { name: "片单甲", exact: true }).click({ button: "right" });
    await page.getByRole("menuitem", { name: "新建子片单" }).click();
    const childInput = tree.locator(".mp-collection-inline-form input");
    await childInput.fill("片单甲子");
    await childInput.press("Enter");
    await expect(tree.getByRole("treeitem", { name: "片单甲子", exact: true })).toBeVisible();
    expect(await tree.getByRole("treeitem", { name: "片单乙", exact: true }).locator(".mp-collection-disclosure-spacer").count()).toBe(1);
    const selected = tree.locator('.mp-collection-tree-item[data-depth="0"]').filter({ has: page.locator(':scope > .mp-collection-tree-row .mp-collection-tree-name[title="片单甲"]') }).first();
    const selectedName = selected.locator(":scope > .mp-collection-tree-row > .mp-collection-tree-name");
    const selectedRow = selected.locator(":scope > .mp-collection-tree-row");
    await selectedName.click();
    if (width <= 1024) {
      // Choosing a list in the narrow drawer closes it; reopen so the tree states are measured and shot.
      await page.getByRole("button", { name: "显示片单树（Ctrl+Shift+B）" }).click();
      await expect(tree).toBeVisible();
    }
    const nameBg = await selectedName.evaluate((node) => getComputedStyle(node).backgroundColor);
    expect(nameBg).toBe("rgba(0, 0, 0, 0)");
    const rowBg = await selectedRow.evaluate((node) => getComputedStyle(node).backgroundColor);
    expect(rowBg).not.toBe("rgba(0, 0, 0, 0)");
    // UI-21: the focusable tree item carries the control radius.
    const treeRadius = await selected.evaluate((node) => getComputedStyle(node).borderRadius);
    expect(treeRadius).not.toBe("0px");

    if (width === 980) {
      // UI-37: the drawer starts at the panel's left edge below the sticky head; the segments stay usable.
      const geometry = await page.evaluate(() => {
        const panel = document.querySelector<HTMLElement>(".mp-library-page")!.getBoundingClientRect();
        const head = document.querySelector<HTMLElement>(".mp-library-sticky")!.getBoundingClientRect();
        const drawer = document.querySelector<HTMLElement>(".mp-collections-sidebar")!.getBoundingClientRect();
        const scrim = document.querySelector<HTMLElement>(".mp-collection-drawer-scrim")!.getBoundingClientRect();
        const segment = document.querySelector<HTMLElement>(".mp-library-sticky .mp-segmented button")!;
        const rect = segment.getBoundingClientRect();
        const hit = document.elementFromPoint(rect.left + rect.width / 2, rect.top + rect.height / 2);
        return {
          panelLeft: panel.left, panelBottom: panel.bottom, headBottom: head.bottom,
          drawerLeft: drawer.left, drawerTop: drawer.top, drawerBottom: drawer.bottom,
          scrimLeft: scrim.left, scrimTop: scrim.top,
          segmentHit: Boolean(hit && segment.contains(hit)),
        };
      });
      expect(Math.abs(geometry.drawerLeft - geometry.panelLeft), JSON.stringify(geometry)).toBeLessThanOrEqual(1);
      expect(Math.abs(geometry.drawerTop - geometry.headBottom), JSON.stringify(geometry)).toBeLessThanOrEqual(1);
      expect(Math.abs(geometry.drawerBottom - geometry.panelBottom), JSON.stringify(geometry)).toBeLessThanOrEqual(1);
      expect(geometry.scrimLeft).toBeLessThanOrEqual(geometry.panelLeft + 1);
      expect(geometry.scrimTop).toBeGreaterThanOrEqual(geometry.headBottom - 1);
      expect(geometry.segmentHit, "segments stay hit while the drawer is open").toBe(true);
    }
    await page.screenshot({ path: path.join(SHOTS_DIR, `ui26-ui37-collections-tree-${width}.png`) });
  });

  test(`UI-13/14/15/16/35 settings at ${width}`, async ({ page }) => {
    test.setTimeout(90_000);
    await signIn(page, width, "m7b");
    await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
    await page.getByRole("button", { name: "设置", exact: true }).click();
    const dialog = page.getByRole("dialog", { name: "设置" });
    await expect(dialog).toBeVisible();

    // UI-16: every category has a shared icon next to its label.
    const navIcons = await dialog.locator(".mp-settings-nav-item").evaluateAll((nodes) =>
      nodes.map((node) => node.querySelector("svg")?.getAttribute("data-icon") ?? ""));
    expect(navIcons).toHaveLength(7);
    expect(navIcons.every(Boolean)).toBe(true);
    await page.screenshot({ path: path.join(SHOTS_DIR, `ui16-settings-basic-${width}.png`) });

    // UI-35b / LC-73: cache group moved from 通知 to 关于 under 诊断与日志.
    await dialog.getByRole("button", { name: "通知" }).click();
    await expect(dialog.getByRole("button", { name: "清理缓存" })).toHaveCount(0);
    await dialog.getByRole("button", { name: "关于" }).click();
    await expect(dialog.getByRole("heading", { name: "本地缓存" })).toBeVisible();
    await expect(dialog.getByRole("button", { name: "清理缓存" })).toBeVisible();
    await page.screenshot({ path: path.join(SHOTS_DIR, `ui35-about-${width}.png`) });

    // UI-13 / UI-35c: the scroll container reserves its gutter on every category.
    const gutter = await dialog.locator(".mp-settings-scroll").evaluate((node) => getComputedStyle(node).scrollbarGutter);
    expect(gutter).toContain("stable");
    const scrollWidths: number[] = [];
    for (const label of ["基本", "外观", "关于"]) {
      await dialog.getByRole("button", { name: label }).click();
      scrollWidths.push(await dialog.locator(".mp-settings-scroll").evaluate((node) => node.clientWidth));
    }
    expect(Math.max(...scrollWidths) - Math.min(...scrollWidths)).toBeLessThanOrEqual(1);

    // UI-15 / UI-35d / UI-35a: download controls share one height and one field style; short dir is whole.
    await dialog.getByRole("button", { name: "下载到 PC" }).click();
    const rateInput = dialog.getByRole("textbox", { name: "全局下载限速" });
    await expect(rateInput).toBeVisible();
    const controlHeights = await dialog.evaluate(() => {
      const input = document.querySelector<HTMLElement>(".mp-settings-scroll .mp-rate-limit-input")!;
      const button = input.closest(".mp-rate-limit-control")!.querySelector<HTMLElement>("button")!;
      return {
        input: input.getBoundingClientRect().height,
        button: button.getBoundingClientRect().height,
        inputShadow: getComputedStyle(input).boxShadow,
        inputBorder: getComputedStyle(input).borderTopWidth,
      };
    });
    expect(Math.abs(controlHeights.input - controlHeights.button)).toBeLessThanOrEqual(1);
    expect(controlHeights.input).toBeGreaterThanOrEqual(39);
    expect(controlHeights.inputShadow).not.toBe("none");
    const dir = await dialog.evaluate(() => {
      const label = document.querySelector<HTMLElement>(".mp-dir-label")!;
      const tail = document.querySelector<HTMLElement>(".mp-dir-tail")!;
      return { text: label.textContent, scrollWidth: tail.scrollWidth, clientWidth: tail.clientWidth };
    });
    expect(dir.text).toBe("下载");
    expect(dir.scrollWidth).toBeLessThanOrEqual(dir.clientWidth);
    await page.screenshot({ path: path.join(SHOTS_DIR, `ui35-download-${width}.png`) });

    // UI-14: a successful instant setting shows no 已保存 chip and the section below does not jump.
    await dialog.getByRole("button", { name: "外观" }).click();
    const effectsTitle = dialog.getByRole("heading", { name: "背景效果" });
    const before = await effectsTitle.boundingBox();
    await dialog.getByRole("button", { name: "虹彩柔光" }).click();
    await expect(dialog.getByRole("button", { name: "虹彩柔光" })).toHaveAttribute("aria-pressed", "true");
    await page.waitForTimeout(250);
    expect(await dialog.getByText("已保存", { exact: true }).count()).toBe(0);
    const after = await effectsTitle.boundingBox();
    expect(Math.abs(after!.y - before!.y)).toBeLessThanOrEqual(1);
    await page.screenshot({ path: path.join(SHOTS_DIR, `ui14-appearance-${width}.png`) });
  });

  test(`UI-25/UI-33 dialogs share one width, body padding and material at ${width}`, async ({ page }) => {
    test.setTimeout(180_000);

    // Archive password dialog
    await signIn(page, width, "m5b");
    await page.getByRole("option", { name: /剪辑工程模板\.zip/ }).dblclick();
    await expect(page.getByRole("dialog", { name: "在线解压 · 需要密码" })).toBeVisible();
    await assertDialogMetrics(page, `ui33-archive-password-${width}.png`);
    await page.keyboard.press("Escape");

    // Rename and download-to-PC dialogs
    await signIn(page, width, "m7a");
    await page.getByRole("option").first().click({ button: "right" });
    await page.getByRole("menuitem", { name: "重命名" }).click();
    await expect(page.getByRole("dialog", { name: "重命名" })).toBeVisible();
    await assertDialogMetrics(page, `ui33-rename-${width}.png`);
    await page.keyboard.press("Escape");
    await page.getByRole("option").first().click({ button: "right" });
    await page.getByRole("menuitem", { name: "下载到 PC" }).click();
    await expect(page.getByRole("dialog", { name: "下载到 PC" })).toBeVisible();
    await assertDialogMetrics(page, `ui33-download-${width}.png`);
    await page.keyboard.press("Escape");

    // Share dialog of a folder: no 0 B line; shared padding.
    const folder = page.locator(".mp-file-grid [role=option]").filter({ hasText: "旅行照片" }).first();
    if (await folder.count()) {
      await folder.click({ button: "right" });
      await page.getByRole("menuitem", { name: "分享", exact: true }).click();
      await expect(page.getByRole("dialog", { name: "分享详情" })).toBeVisible();
      expect(await page.locator(".mp-share-summary").textContent()).not.toContain("0 B");
      await assertDialogMetrics(page, `ui33-share-folder-${width}.png`);
      await page.keyboard.press("Escape");
    }

    // Move dialog (片单) with the common head, width and padding
    await signIn(page, width, "m7b");
    await page.getByRole("option").first().click({ button: "right" });
    await page.getByRole("menuitem", { name: "加入片单" }).click();
    await page.getByRole("menuitem", { name: "选择片单…" }).click();
    const picker = page.getByRole("dialog", { name: "加入片单" });
    await picker.getByRole("textbox", { name: "新片单名称" }).fill("移动目标");
    await picker.getByRole("button", { name: "新建片单" }).click();
    await expect(picker.getByRole("checkbox", { name: "移动目标" })).toBeChecked();
    await picker.getByRole("button", { name: "完成" }).click();
    await page.getByRole("button", { name: "影库", exact: true }).click();
    await page.getByRole("button", { name: "片单", exact: true }).click();
    if (width <= 1024) await page.getByRole("button", { name: "显示片单树（Ctrl+Shift+B）" }).click();
    const tree = page.getByRole("region", { name: "片单树" });
    await tree.getByRole("treeitem", { name: "移动目标", exact: true }).click({ button: "right" });
    await page.getByRole("menuitem", { name: "移动到…" }).click();
    await expect(page.getByRole("dialog", { name: "移动到…" })).toBeVisible();
    await assertDialogMetrics(page, `ui25-move-dialog-${width}.png`);
    await page.keyboard.press("Escape");

    // Cloud create dialog (body slot) and upload confirm dialog (body slot) share the same padding.
    await page.locator(".mp-toolbar").getByRole("button", { name: "云下载", exact: true }).click();
    await expect(page.getByRole("dialog", { name: "粘贴链接或打开种子" })).toBeVisible();
    await assertDialogMetrics(page, `ui33-cloud-create-${width}.png`);
    await page.keyboard.press("Escape");

    await signIn(page, width, "m5a-uploads", "&uploadPending=1");
    await page.getByRole("button", { name: "上传", exact: true }).click();
    await page.getByRole("menuitem", { name: "上传文件", exact: true }).click();
    await expect(page.getByRole("dialog", { name: "确认上传" })).toBeVisible();
    await assertDialogMetrics(page, `ui33-upload-confirm-${width}.png`);
  });

  test(`UI-23/LC-40 manual code editor opens in the 番号 row with matching 40px controls at ${width}`, async ({ page }) => {
    test.setTimeout(90_000);
    await openLibrarySeeds(page, width);
    await page.locator(".mp-work-poster-wall .mp-work-poster-title").first().dblclick();
    await expect(page.locator(".mp-work-heading h1")).toBeVisible();
    await page.locator('button[aria-label="更多"]').click();
    await page.getByRole("menuitem", { name: "手动填番号" }).click();
    const input = page.getByRole("textbox", { name: "手动填番号" });
    await expect(input).toBeVisible();
    const meta = await input.evaluate((node) => {
      const dd = node.closest("dd");
      const dt = dd?.previousElementSibling;
      const form = node.closest("form");
      const buttons = Array.from(form?.querySelectorAll("button") ?? []);
      return {
        inMeta: Boolean(node.closest(".mp-lib-meta")),
        label: dt?.textContent ?? "",
        inputHeight: node.getBoundingClientRect().height,
        buttonHeights: buttons.map((button) => button.getBoundingClientRect().height),
      };
    });
    expect(meta.inMeta).toBe(true);
    expect(meta.label).toBe("番号");
    expect(Math.abs(meta.inputHeight - 40)).toBeLessThanOrEqual(1);
    for (const height of meta.buttonHeights) expect(Math.abs(height - meta.inputHeight)).toBeLessThanOrEqual(1);
    await input.fill("???");
    await page.getByRole("button", { name: "保存", exact: true }).click();
    await expect(page.getByText("番号格式不对")).toBeVisible();
    await expect(input).toHaveValue("???");
    await page.screenshot({ path: path.join(SHOTS_DIR, `ui23-manual-code-${width}.png`) });
  });
}
