import { expect, test, type Locator, type Page } from "@playwright/test";

const LONG_FOLDER_NAME = "这是一个用于验证单行省略号和完整标题提示的超长文件夹名称并且继续延伸以确保页面标题也会按可用宽度正确截断";

async function signIn(page: Page, scenario: string, width = 980, height = 700) {
  await page.setViewportSize({ width, height });
  await page.goto(`/?scenario=${scenario}&chrome=hidden&delayMs=0`);
  await page.getByRole("button", { name: "发起授权登录" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
}

async function expectEllipsis(target: Locator, title: string) {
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
  expect(style).toMatchObject({ overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap", clipped: true });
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
  const trigger = page.getByRole("button", { name: "展开上级目录" });
  await expect(trigger).toBeVisible();
  await expect(trigger.locator('[data-icon="ellipsis"]')).toBeVisible();
});

test("cloud textarea has no resize grip, uses a thin scrollbar, and grows only to six lines", async ({ page }) => {
  await signIn(page, "m5b", 1440, 900);
  await page.getByRole("button", { name: "云下载", exact: true }).click();
  const textarea = page.getByRole("dialog", { name: "粘贴链接或打开种子" }).getByRole("textbox");
  const initial = await textarea.evaluate((element) => ({
    height: element.getBoundingClientRect().height,
    resize: getComputedStyle(element).resize,
    scrollbarWidth: getComputedStyle(element).scrollbarWidth,
  }));
  expect(initial.resize).toBe("none");
  expect(initial.scrollbarWidth).toBe("thin");

  await textarea.fill("one\ntwo\nthree");
  const threeLines = await textarea.evaluate((element) => element.getBoundingClientRect().height);
  expect(threeLines).toBeGreaterThan(initial.height);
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

for (const reducedMotion of [false, true]) {
  test(`folder navigation uses the directional transition${reducedMotion ? " with opacity only under reduced motion" : ""}`, async ({ page }) => {
    await page.emulateMedia({ reducedMotion: reducedMotion ? "reduce" : "no-preference" });
    await signIn(page, "pagination", 980, 700);
    await page.getByRole("option", { name: /旅行照片/ }).dblclick();
    await expect.poll(() => page.evaluate(() => document.getAnimations().some((animation) =>
      (animation.effect as KeyframeEffect | null)?.target instanceof HTMLElement
      && ((animation.effect as KeyframeEffect).target as HTMLElement).classList.contains("mp-page-slot"),
    ))).toBe(true);
    const frames = await page.locator("main.mp-page-slot").evaluate((slot) => {
      const animation = document.getAnimations().find((candidate) => (candidate.effect as KeyframeEffect | null)?.target === slot);
      return (animation?.effect as KeyframeEffect | null)?.getKeyframes() ?? [];
    });
    expect(frames.length).toBeGreaterThan(0);
    if (reducedMotion) expect(frames.every((frame) => frame.transform === undefined || frame.transform === "none")).toBe(true);
    else expect(frames.some((frame) => String(frame.transform).includes("8px"))).toBe(true);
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
