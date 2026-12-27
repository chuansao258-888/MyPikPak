import path from "node:path";
import { expect, test, type Locator, type Page } from "@playwright/test";

const longName = "旅行照片非常长的文件夹名称".repeat(18);
const veryLongName = `${longName}${longName}`;

async function setTitle(title: Locator, name: string) {
  await title.evaluate((node, value) => {
    node.textContent = value;
    node.setAttribute("title", value);
  }, name);
}

async function contentRight(row: Locator) {
  return row.evaluate((node) => {
    const box = node.getBoundingClientRect();
    return box.right - (Number.parseFloat(getComputedStyle(node).paddingRight) || 0);
  });
}

/** Right edge of the right-most visible interactive control on the row, whatever container holds it. */
async function rightmostControlRight(row: Locator) {
  return row.evaluate((node) => {
    let right = -Infinity;
    for (const control of node.querySelectorAll<HTMLElement>("button, select, .mp-view-toggle")) {
      const box = control.getBoundingClientRect();
      if (box.width > 0 && box.height > 0) right = Math.max(right, box.right);
    }
    return right;
  });
}

async function headerGeometry(title: Locator) {
  return title.evaluate((node) => {
    const titleBox = node.getBoundingClientRect();
    const group = node.closest(".mp-content-title-group")!;
    const row = group.closest(".mp-content-title-row") as HTMLElement;
    const trailing = group.querySelector<HTMLElement>(".mp-page-header-trailing")!;
    const toggle = trailing.querySelector<HTMLElement>(".mp-view-toggle")!;
    const sort = trailing.querySelector<HTMLElement>(".mp-sort-trigger");
    const first = sort ?? toggle;
    const rowBox = row.getBoundingClientRect();
    return {
      titleRight: titleBox.right,
      titleWidth: titleBox.width,
      // SEL-R2: 全选 / the selection summary now end the row, so measure its last control.
      toggleRight: Math.max(...[...row.querySelectorAll<HTMLElement>("button")].filter((b) => b.offsetParent !== null).map((b) => b.getBoundingClientRect().right)),
      firstX: first.getBoundingClientRect().x,
      contentRight: rowBox.right - (Number.parseFloat(getComputedStyle(row).paddingRight) || 0),
    };
  });
}

async function signIn(page: Page, scenario: string, width: number) {
  await page.setViewportSize({ width, height: 700 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto(`/?scenario=${scenario}&chrome=hidden&delayMs=0`);
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
}

// Until a lazy page chunk resolves, the app paints PageShell: the page title with no controls
// (first-paint.spec.ts: fp_no_suspense_blank_on_first_visit / fp_preloaded_page_renders_without_shell).
// The shell's heading is visible, so it must not be mistaken for the settled page.
async function pageSettled(page: Page) {
  await expect(page.locator("[data-page-shell]")).toHaveCount(0);
  // The shell mounts a tick after the nav click, so also wait for the real page's title-row controls.
  await expect(page.locator(".mp-content-title-row:visible button:visible").first()).toBeVisible();
  await expect(page.locator("[data-page-shell]")).toHaveCount(0);
}

for (const width of [1440, 980]) {
  test(`hdr_2_files_controls_trailing_at_${width}`, async ({ page }) => {
    await signIn(page, "long-title", width);
    await page.getByRole("option", { name: /旅行照片非常长/ }).dblclick();

    const header = page.locator(".mp-content-title-row:visible");
    const title = header.locator(".mp-page-title");
    const originalName = await title.getAttribute("title");
    await expect(title).toHaveAttribute("title", originalName!);

    await setTitle(title, "短文件夹");
    const short = await headerGeometry(title);

    await setTitle(title, longName);
    const long = await headerGeometry(title);
    expect(long.titleWidth).toBeGreaterThan(width === 1440 ? 600 : 500);

    await setTitle(title, veryLongName);
    const veryLong = await headerGeometry(title);

    for (const geometry of [short, long, veryLong]) {
      expect(Math.abs(geometry.toggleRight - geometry.contentRight)).toBeLessThanOrEqual(1);
      expect(geometry.titleRight).toBeLessThanOrEqual(geometry.firstX - 12 + 1);
    }
    expect(Math.abs(long.firstX - short.firstX)).toBeLessThanOrEqual(1);
    expect(Math.abs(veryLong.firstX - short.firstX)).toBeLessThanOrEqual(1);

    await expect(title).toHaveCSS("white-space", "nowrap");
    await expect(title).toHaveCSS("text-overflow", "ellipsis");
    await expect(title).toHaveAttribute("title", veryLongName);
  });

  test(`hdr_2_pages_controls_trailing_at_${width}`, async ({ page }) => {
    const row = page.locator(".mp-content-title-row:visible");

    await signIn(page, "m4-writes", width);
    await page.getByRole("navigation").getByRole("button", { name: "回收站", exact: true }).click();
    await expect(page.getByRole("heading", { name: "回收站", exact: true })).toBeVisible();
    await pageSettled(page);
    expect(Math.abs(await rightmostControlRight(row) - await contentRight(row))).toBeLessThanOrEqual(1);
    // A long title does not move the toggle.
    const trashTitle = row.locator(".mp-page-title");
    const toggle = row.locator(".mp-view-toggle");
    const toggleBefore = (await toggle.boundingBox())!;
    await setTitle(trashTitle, veryLongName);
    const toggleAfter = (await toggle.boundingBox())!;
    expect(Math.abs(toggleAfter.x - toggleBefore.x)).toBeLessThanOrEqual(1);
    expect(Math.abs(await rightmostControlRight(row) - await contentRight(row))).toBeLessThanOrEqual(1);

    await signIn(page, "m5a-uploads", width);
    await page.getByRole("navigation").getByRole("button", { name: "传输", exact: true }).click();
    await expect(page.getByRole("heading", { name: "传输", exact: true })).toBeVisible();
    await pageSettled(page);
    expect(Math.abs(await rightmostControlRight(row) - await contentRight(row))).toBeLessThanOrEqual(1);

    await signIn(page, "history-list", width);
    await page.getByRole("button", { name: "播放历史" }).click();
    await expect(page.getByRole("heading", { name: "播放历史", exact: true })).toBeVisible();
    await pageSettled(page);
    expect(Math.abs(await rightmostControlRight(row) - await contentRight(row))).toBeLessThanOrEqual(1);
  });

  test(`hdr_3_breadcrumb_current_fills_row_at_${width}`, async ({ page }) => {
    await signIn(page, "long-title", width);
    await page.getByRole("option", { name: /旅行照片非常长/ }).dblclick();

    const row = page.locator(".mp-breadcrumb-row:visible");
    const current = row.locator(".mp-crumb-current");
    await expect(current).toBeVisible();

    await current.evaluate((node) => { node.textContent = "旅行照片非常长的文件夹名称".repeat(18); });
    const long = await current.evaluate((node) => {
      const box = node.getBoundingClientRect();
      const nav = node.closest(".mp-breadcrumb-row") as HTMLElement;
      const navBox = nav.getBoundingClientRect();
      const style = getComputedStyle(node);
      return {
        width: box.width,
        right: box.right,
        rowContentRight: navBox.right - (Number.parseFloat(getComputedStyle(nav).paddingRight) || 0),
        scrollWidth: node.scrollWidth,
        clientWidth: node.clientWidth,
        whiteSpace: style.whiteSpace,
        textOverflow: style.textOverflow,
      };
    });
    expect(long.width).toBeGreaterThan(width === 1440 ? 600 : 450);
    expect(Math.abs(long.right - long.rowContentRight)).toBeLessThanOrEqual(1);
    expect(long.scrollWidth).toBeGreaterThan(long.clientWidth);
    expect(long.whiteSpace).toBe("nowrap");
    expect(long.textOverflow).toBe("ellipsis");

    const short = await current.evaluate((node) => {
      node.textContent = "短";
      const box = node.getBoundingClientRect();
      const range = document.createRange();
      range.selectNodeContents(node);
      return { width: box.width, textWidth: range.getBoundingClientRect().width };
    });
    expect(Math.abs(short.width - short.textWidth)).toBeLessThanOrEqual(1);
  });

  test(`ru_09_trash_and_files_toggle_match_at_${width}`, async ({ page }) => {
    await page.setViewportSize({ width, height: 700 });
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/?scenario=m4-writes&chrome=hidden&delayMs=0");
    await page.getByRole("button", { name: "使用 Google 登录" }).click();
    const filesToggle = page.locator(".mp-content-title-row:visible .mp-view-toggle");
    await expect(filesToggle).toBeVisible();
    await page.getByRole("navigation").getByRole("button", { name: "回收站", exact: true }).click();
    const trashToggle = page.locator(".mp-content-title-row:visible .mp-view-toggle");
    await expect(trashToggle).toBeVisible();

    const compare = async () => {
      const files = await filesToggle.evaluate((group) => ({
        html: group.innerHTML,
        buttons: Array.from(group.querySelectorAll("button")).map((button) => ({
          className: button.className,
          pressed: button.getAttribute("aria-pressed"),
          color: getComputedStyle(button).color,
          background: getComputedStyle(button).backgroundColor,
        })),
      }));
      const trash = await trashToggle.evaluate((group) => ({
        html: group.innerHTML,
        buttons: Array.from(group.querySelectorAll("button")).map((button) => ({
          className: button.className,
          pressed: button.getAttribute("aria-pressed"),
          color: getComputedStyle(button).color,
          background: getComputedStyle(button).backgroundColor,
        })),
      }));
      expect(trash).toEqual(files);
    };

    for (const label of ["网格视图", "列表视图"]) {
      await filesToggle.getByRole("button", { name: label }).click();
      await trashToggle.getByRole("button", { name: label }).click();
      await compare();
    }
  });
}

test("hdr_2_collection_title_single_line", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("/?scenario=col3-cinema&chrome=hidden&delayMs=0&driveTest=1", { timeout: 12_000 });
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await page.getByRole("button", { name: "影库", exact: true }).click();
  await page.getByRole("button", { name: "片单", exact: true }).click();
  const stage = page.locator(".mp-cinema-stage");
  // ca6bbf7d (v0.6.1-beta.1): overview shelf cards open on double-click; a single click selects.
  await stage.getByRole("button", { name: /^私人影库 .*部作品/ }).dblclick();
  await expect(stage.getByRole("heading", { name: "私人影库", exact: true, level: 2 })).toBeVisible();

  const title = stage.locator(".mp-cinema-title h2");
  const toggle = stage.locator(".mp-cinema-title .mp-view-toggle");
  const toggleBefore = (await toggle.boundingBox())!;
  const longCollection = "旅行照片与影片收藏合集".repeat(12);
  await title.evaluate((node, value) => {
    node.textContent = value;
    node.setAttribute("title", value);
  }, longCollection);

  const metrics = await stage.locator(".mp-cinema-title").evaluate((row) => {
    const heading = row.querySelector<HTMLElement>("h2")!;
    const viewToggle = row.querySelector<HTMLElement>(".mp-view-toggle")!;
    const headingBox = heading.getBoundingClientRect();
    const toggleBox = viewToggle.getBoundingClientRect();
    const style = getComputedStyle(heading);
    return {
      headingCenter: headingBox.top + headingBox.height / 2,
      toggleCenter: toggleBox.top + toggleBox.height / 2,
      toggleRight: toggleBox.right,
      headingHeight: headingBox.height,
      textOverflow: style.textOverflow,
      whiteSpace: style.whiteSpace,
      hasTitle: Boolean(heading.getAttribute("title")),
    };
  });
  const toggleAfter = (await toggle.boundingBox())!;

  expect(Math.abs(metrics.headingCenter - metrics.toggleCenter)).toBeLessThanOrEqual(2);
  expect(Math.abs((toggleAfter.x + toggleAfter.width) - (toggleBefore.x + toggleBefore.width))).toBeLessThanOrEqual(1);
  expect(metrics.toggleRight).toBeCloseTo(toggleBefore.x + toggleBefore.width, 0);
  expect(metrics.headingHeight).toBeLessThanOrEqual(48);
  expect(metrics.textOverflow).toBe("ellipsis");
  expect(metrics.whiteSpace).toBe("nowrap");
  expect(metrics.hasTitle).toBe(true);
});

// UIF shell item 7: shared components carry the truncation entry point themselves
// (poster code, work reel name, work detail h1 two-line clamp, recent collection
// submenu label, checkbox label). Long text must ellipsize/clamp, never overflow
// or wrap unexpectedly, at both 1440 and 980.
const sharedLongText = "这是一个用于验证共享组件文字截断与完整标题提示的超长名称并且继续延伸确保它一定会溢出可用宽度";
for (const width of [1440, 980]) {
  test(`shared_truncation_work_surfaces_at_${width}`, async ({ page }) => {
    const height = width === 980 ? 720 : 900;
    await page.setViewportSize({ width, height });
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/?scenario=col3-cinema&chrome=hidden&delayMs=0&driveTest=1", { timeout: 15_000 });
    await page.getByRole("button", { name: "使用 Google 登录" }).click();
    await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
    await page.getByRole("button", { name: "影库", exact: true }).click();
    await page.getByRole("button", { name: "片单", exact: true }).click();
    const stage = page.locator(".mp-cinema-stage");
    await stage.getByRole("button", { name: /^私人影库 .*部作品/ }).dblclick();
    await expect(stage.getByRole("heading", { name: "私人影库", exact: true, level: 2 })).toBeVisible();

    const longWork = `${sharedLongText}${sharedLongText}`;
    await page.evaluate((name) => window.previewDriveChangeTest?.changeCinemaFolder?.("col3-work-2", { name }), longWork);

    const poster = page.locator(".mp-work-poster-card").filter({ hasText: longWork.slice(0, 12) }).first();
    await expect.poll(async () => {
      if (await poster.count()) return true;
      await page.locator(".mp-collections-scroll").evaluate((element) => { element.scrollTop += Math.max(240, element.clientHeight - 160); });
      return false;
    }, { timeout: 10_000, intervals: [120] }).toBe(true);

    const code = poster.locator(".mp-work-poster-code");
    await expect(code).toHaveClass(/mp-text-truncate/);
    const codeMetrics = await code.evaluate((node, value) => {
      node.textContent = value;
      node.setAttribute("title", value);
      const style = getComputedStyle(node);
      return {
        whiteSpace: style.whiteSpace, textOverflow: style.textOverflow,
        clipped: node.scrollWidth > node.clientWidth + 1, title: node.getAttribute("title"),
      };
    }, sharedLongText);
    expect(codeMetrics.whiteSpace).toBe("nowrap");
    expect(codeMetrics.textOverflow).toBe("ellipsis");
    expect(codeMetrics.clipped).toBe(true);
    expect(codeMetrics.title).toBe(sharedLongText);

    await poster.locator(".mp-work-poster-title").dblclick();
    const workTitle = stage.getByRole("heading", { name: longWork, exact: true, level: 1 });
    await expect(workTitle).toBeVisible();
    const titleMetrics = await workTitle.evaluate((node) => {
      const style = getComputedStyle(node) as CSSStyleDeclaration & { webkitLineClamp: string };
      return {
        lineClamp: style.webkitLineClamp, whiteSpace: style.whiteSpace,
        title: node.getAttribute("title"), clippedHeight: node.scrollHeight > node.clientHeight + 1,
      };
    });
    expect(titleMetrics.lineClamp).toBe("2");
    expect(titleMetrics.whiteSpace).toBe("normal");
    expect(titleMetrics.title).toBe(longWork);
    expect(titleMetrics.clippedHeight).toBe(true);

    const reelName = stage.locator(".mp-work-reel-name").first();
    await expect(reelName).toBeVisible();
    const reelMetrics = await reelName.evaluate((node, value) => {
      node.textContent = value;
      node.setAttribute("title", value);
      const style = getComputedStyle(node);
      return {
        whiteSpace: style.whiteSpace, textOverflow: style.textOverflow,
        clipped: node.scrollWidth > node.clientWidth + 1, title: node.getAttribute("title"),
      };
    }, sharedLongText);
    expect(reelMetrics.whiteSpace).toBe("nowrap");
    expect(reelMetrics.textOverflow).toBe("ellipsis");
    expect(reelMetrics.clipped).toBe(true);
    expect(reelMetrics.title).toBe(sharedLongText);
  });

  test(`shared_truncation_shell_surfaces_at_${width}`, async ({ page }) => {
    const height = width === 980 ? 720 : 900;
    await page.setViewportSize({ width, height });
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/?scenario=m7b&chrome=hidden&delayMs=0");
    await page.getByRole("button", { name: "使用 Google 登录" }).click();
    await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();

    await page.evaluate((name) => {
      localStorage.setItem(`mypikpak.collections.recent:${encodeURIComponent("演示账号 A")}`, JSON.stringify([{ id: "recent-long", name }]));
      window.dispatchEvent(new CustomEvent("mypikpak:collection-recent", { detail: "演示账号 A" }));
    }, sharedLongText);
    await page.getByRole("option").first().click({ button: "right" });
    const trigger = page.getByRole("menuitem", { name: "加入片单", exact: true });
    await expect(trigger).toBeVisible();
    await trigger.hover();
    const submenu = page.getByRole("menu", { name: "最近使用的片单" });
    await expect(submenu).toBeVisible();
    const submenuLabel = submenu.locator("button span").filter({ hasText: sharedLongText.slice(0, 10) }).first();
    await expect(submenuLabel).toHaveAttribute("title", sharedLongText);
    const submenuMetrics = await submenuLabel.evaluate((node) => {
      const style = getComputedStyle(node);
      return { whiteSpace: style.whiteSpace, textOverflow: style.textOverflow, clipped: node.scrollWidth > node.clientWidth + 1 };
    });
    expect(submenuMetrics.whiteSpace).toBe("nowrap");
    expect(submenuMetrics.textOverflow).toBe("ellipsis");
    expect(submenuMetrics.clipped).toBe(true);
    await page.keyboard.press("Escape");

    const checkboxModulePath = `/@fs/${path.resolve(import.meta.dirname, "../../src/components/Checkbox.tsx").replaceAll("\\", "/")}`;
    await page.evaluate(async ({ modulePath, label }) => {
      const moduleGraph = await fetch("/main.tsx").then((response) => response.text());
      const reactUrl = moduleGraph.match(/from "([^"]*react\.js\?v=[^"]+)"/)?.[1];
      const clientUrl = moduleGraph.match(/from "([^"]*react-dom_client\.js\?v=[^"]+)"/)?.[1];
      if (!reactUrl || !clientUrl) throw new Error("Vite React entrypoints were not found");
      const reactModule = await import(reactUrl);
      const clientModule = await import(clientUrl);
      const react = reactModule.default ?? reactModule;
      const client = clientModule.default ?? clientModule;
      const { Checkbox } = await import(modulePath);
      const host = document.createElement("div");
      host.id = "trunc-checkbox-host";
      host.style.cssText = "position: fixed; left: 20px; bottom: 20px; width: 220px; background: white; padding: 8px; z-index: 9999;";
      document.body.append(host);
      client.createRoot(host).render(react.createElement(Checkbox, { checked: false, onChange() {}, label }));
    }, { modulePath: checkboxModulePath, label: sharedLongText });
    const checkboxLabel = page.locator("#trunc-checkbox-host .mp-checkbox-label");
    await expect(checkboxLabel).toBeVisible();
    await expect(checkboxLabel).toHaveAttribute("title", sharedLongText);
    const checkboxMetrics = await checkboxLabel.evaluate((node) => {
      const style = getComputedStyle(node);
      return { whiteSpace: style.whiteSpace, textOverflow: style.textOverflow, clipped: node.scrollWidth > node.clientWidth + 1 };
    });
    expect(checkboxMetrics.whiteSpace).toBe("nowrap");
    expect(checkboxMetrics.textOverflow).toBe("ellipsis");
    expect(checkboxMetrics.clipped).toBe(true);
  });
}
