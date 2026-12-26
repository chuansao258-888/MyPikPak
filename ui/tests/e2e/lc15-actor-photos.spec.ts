import fs from "node:fs";
import path from "node:path";
import { expect, test, type Page } from "@playwright/test";
import { openLibraryImport } from "./helpers/library";

// UI-19: this round's screenshots keep the app's own scrollbars visible.
test.use({
  locale: "zh-CN",
  timezoneId: "Asia/Singapore",
  deviceScaleFactor: 1,
  launchOptions: { ignoreDefaultArgs: ["--hide-scrollbars"] },
});

const SHOTS_DIR = process.env.LC15_SHOTS_DIR || path.resolve(import.meta.dirname, "../../../.local/runs/lc15/shots-r8");
const VIEWPORTS = [
  { width: 1440, height: 900 },
  { width: 980, height: 720 },
] as const;
type Viewport = (typeof VIEWPORTS)[number];

test.beforeAll(() => {
  fs.mkdirSync(SHOTS_DIR, { recursive: true });
});

async function openActors(page: Page, viewport: Viewport, extra = ""): Promise<void> {
  await page.setViewportSize(viewport);
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto(`/?scenario=library&chrome=hidden&delayMs=0${extra}`, { timeout: 15_000 });
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await page.getByRole("button", { name: "影库", exact: true }).click();
  await openLibraryImport(page, viewport.width);
  const dialog = page.getByRole("dialog", { name: "导入到影库" });
  for (const name of ["A", "B"]) await dialog.getByRole("button", { name: `选择 影库示例 ${name}` }).click();
  await dialog.getByRole("button", { name: "导入", exact: true }).click();
  await expect(page.locator(".mp-work-poster-card").first()).toBeVisible();
  await page.getByRole("group", { name: "影库分段" }).getByRole("button", { name: "演员", exact: true }).click();
  await expect(page.locator(".mp-lib-actor-grid")).toBeVisible();
  await expect(page.locator(".mp-lib-actor")).toHaveCount(12);
}

const actorRow = (page: Page, id: number) => page.locator(`.mp-lib-actor[data-entity-id="${id}"]`);
const photoSlot = (page: Page) => page.locator(".mp-lib-photo-slot");
const fetchButton = (page: Page) => page.getByRole("button", { name: "获取头像", exact: true });

async function expectImageLoaded(locator: ReturnType<typeof actorRow>): Promise<void> {
  await expect.poll(async () => locator.locator(".mp-lib-avatar img").evaluate(
    (img: HTMLImageElement) => img.complete && img.naturalWidth > 0,
  ), { timeout: 5_000 }).toBe(true);
}

// 1121 is the tightest one: the last width at which the sort control still carries its text.
const TOOLS_WIDTHS = [1440, 1121, 1100, 1080, 1040, 1000, 981, 980] as const;

/** U12: the row of the actor tools at every width: the slot 12 px behind the search field, everything on one
 *  line inside the page, nothing over anything else, the button and 停止 never cut. */
async function expectToolsRow(page: Page, state: "idle" | "running" | "notice", back: Viewport, selected = false): Promise<void> {
  await expect(photoSlot(page)).toHaveAttribute("data-state", state);
  for (const width of TOOLS_WIDTHS) {
    await page.setViewportSize({ width, height: back.height });
    await expect(page.locator(".mp-lib-entity-selection-action"), `selection at ${width}`).toHaveCount(selected ? 2 : 0);
    await expect.poll(() => page.evaluate(() => {
      const row = document.querySelector<HTMLElement>(".mp-library-entity-tools")!;
      const box = row.getBoundingClientRect();
      const parts = [...row.children].map((node) => ({ name: node.getAttribute("class") ?? node.tagName, rect: node.getBoundingClientRect() }));
      const faults: string[] = [];
      const slot = parts.findIndex((part) => part.name.includes("mp-lib-photo-slot"));
      if (slot !== 1) faults.push(`slot is child ${slot}`);
      const gap = parts[1]!.rect.left - parts[0]!.rect.right;
      if (Math.abs(gap - 12) > 1) faults.push(`gap ${gap}`);
      const first = row.querySelector(".mp-lib-photo-slot > *")!.getBoundingClientRect();
      if (Math.abs(first.left - parts[1]!.rect.left) > 1) faults.push(`content starts at ${first.left - parts[1]!.rect.left}`);
      parts.forEach((part, index) => {
        if (part.rect.right > box.right + 1) faults.push(`${part.name} ends ${part.rect.right - box.right} px outside`);
        const before = parts[index - 1];
        if (before && part.rect.left < before.rect.right - 1) faults.push(`${part.name} covers ${before.name}`);
        if (Math.abs((part.rect.top + part.rect.bottom) / 2 - (parts[0]!.rect.top + parts[0]!.rect.bottom) / 2) > 2) faults.push(`${part.name} is on another line`);
      });
      for (const button of row.querySelectorAll<HTMLElement>(".mp-btn")) if (button.scrollWidth > button.clientWidth + 1) faults.push(`${button.textContent} is cut`);
      const slotBox = parts[1]!.rect;
      for (const button of row.querySelectorAll<HTMLElement>(".mp-lib-photo-slot .mp-btn")) if (button.getBoundingClientRect().right > slotBox.right + 1) faults.push(`${button.textContent} outside its slot`);
      const wide = document.querySelector<HTMLElement>(".mp-library-panel")!;
      if (wide.scrollWidth > wide.clientWidth) faults.push(`page scrolls sideways ${wide.scrollWidth} > ${wide.clientWidth}`);
      return faults;
    }), { message: `${state} at ${width}`, timeout: 2_000 }).toEqual([]);
  }
  await page.setViewportSize(back);
}

/** A search text with its result count and one selected actor: the fullest row there is. */
async function selectWithSearch(page: Page): Promise<void> {
  await page.getByRole("textbox", { name: "搜索演员" }).fill("い");
  // The answer of the search, not the list before it: a row that leaves the list takes its selection along.
  await expect(page.locator(".mp-library-entity-total")).toHaveText("找到 3 项");
  await expect(page.locator(".mp-lib-actor")).toHaveCount(3);
  await page.locator(".mp-lib-actor").first().click();
  await expect(page.locator(".mp-lib-entity-selection-action")).toHaveCount(2);
}

for (const viewport of VIEWPORTS) {
  const { width } = viewport;
  const shot = (page: Page, name: string) => page.screenshot({ path: path.join(SHOTS_DIR, `${name}-${width}.png`), animations: "disabled" });

  test(`APH actor photos before, running and stop at ${width}x${viewport.height}`, async ({ page }) => {
    test.setTimeout(90_000);
    await openActors(page, viewport, "&actorPhotoDelayMs=8000");

    // Before: APH-R1 order — local photo, cloud avatar, first letter; 获取头像 sits left of the sort.
    await expect(actorRow(page, 101).locator(".mp-lib-avatar")).toHaveAttribute("data-photo-source", "photo");
    await expect(actorRow(page, 102).locator(".mp-lib-avatar")).toHaveAttribute("data-photo-source", "photo");
    await expect(actorRow(page, 103).locator(".mp-lib-avatar")).toHaveAttribute("data-photo-source", "cloud");
    await expect(actorRow(page, 104).locator(".mp-lib-avatar")).toHaveAttribute("data-photo-source", "letter");
    expect(await actorRow(page, 104).locator(".mp-lib-avatar").textContent()).toContain("水");
    await expectImageLoaded(actorRow(page, 101));
    await expect(fetchButton(page)).toBeVisible();
    const slotBox = await photoSlot(page).boundingBox();
    const sortBox = await page.locator(".mp-library-entity-tools .mp-sort-trigger, .mp-library-entity-tools .mp-sort-icon").first().boundingBox();
    expect(slotBox && sortBox).toBeTruthy();
    expect(slotBox!.x + slotBox!.width).toBeLessThanOrEqual(sortBox!.x + 1);
    await shot(page, "actor-photos-before");

    // UI-42: the slot starts 12 px behind the search field, and its content starts with it.
    const searchBox = await page.locator(".mp-library-entity-search").boundingBox();
    expect(Math.abs(slotBox!.x - (searchBox!.x + searchBox!.width) - 12)).toBeLessThanOrEqual(1);
    expect(Math.abs((await fetchButton(page).boundingBox())!.x - slotBox!.x)).toBeLessThanOrEqual(1);

    // Running: optimistic same-frame state at the same place; 停止 right there.
    await fetchButton(page).click();
    await expect(photoSlot(page).getByRole("status")).toHaveText("正在获取头像 0 / 3");
    await expect(page.getByRole("button", { name: "停止", exact: true })).toBeVisible();
    await expect(fetchButton(page)).toHaveCount(0);
    const runningBox = await photoSlot(page).boundingBox();
    expect(Math.abs(runningBox!.x - slotBox!.x)).toBeLessThanOrEqual(1);
    expect(Math.abs((await photoSlot(page).getByRole("status").boundingBox())!.x - slotBox!.x)).toBeLessThanOrEqual(1);
    const sortRunning = await page.locator(".mp-library-entity-tools .mp-sort-trigger, .mp-library-entity-tools .mp-sort-icon").first().boundingBox();
    expect(Math.abs(sortRunning!.x - sortBox!.x)).toBeLessThanOrEqual(1);
    await shot(page, "actor-photos-running");
    await expectToolsRow(page, "running", viewport);

    // Stop: the view leaves the run at once; the button is back when the run has really ended, because the host
    // still counts missing photos.
    await page.getByRole("button", { name: "停止", exact: true }).click();
    await expect(photoSlot(page)).toHaveCount(0);
    await expect(fetchButton(page)).toBeVisible({ timeout: 1_500 });
    await expectToolsRow(page, "idle", viewport);
    await expect(actorRow(page, 104).locator(".mp-lib-avatar")).toHaveAttribute("data-photo-source", "letter");
    await shot(page, "actor-photos-stop");
  });

  test(`APH actor photos done at ${width}x${viewport.height}`, async ({ page }) => {
    test.setTimeout(90_000);
    await openActors(page, viewport, "&actorPhotoDelayMs=120");
    await fetchButton(page).click();
    await expect(photoSlot(page).getByRole("status")).toHaveText("找到 2 位，1 位没有照片", { timeout: 10_000 });
    await expect(fetchButton(page)).toHaveCount(0);
    await expect(actorRow(page, 104).locator(".mp-lib-avatar")).toHaveAttribute("data-photo-source", "photo");
    await expect(actorRow(page, 108).locator(".mp-lib-avatar")).toHaveAttribute("data-photo-source", "photo");
    await expect(actorRow(page, 112).locator(".mp-lib-avatar")).toHaveAttribute("data-photo-source", "letter");
    await expectImageLoaded(actorRow(page, 104));
    await expectImageLoaded(actorRow(page, 108));
    await expectToolsRow(page, "notice", viewport);
    await shot(page, "actor-photos-done");
    // U1: nothing is left to ask for, so the button stays away after the text is gone.
    await expect(photoSlot(page)).toHaveCount(0, { timeout: 9_000 });
    await page.waitForTimeout(500);
    await expect(fetchButton(page)).toHaveCount(0);
  });

  test(`U1 a second run after a stop leaves no button at ${width}x${viewport.height}`, async ({ page }) => {
    test.setTimeout(90_000);
    await openActors(page, viewport, "&actorPhotoDelayMs=700");
    await fetchButton(page).click();
    await expect(actorRow(page, 104).locator(".mp-lib-avatar")).toHaveAttribute("data-photo-source", "photo", { timeout: 5_000 });
    await page.getByRole("button", { name: "停止", exact: true }).click();
    await expect(photoSlot(page)).toHaveCount(0);
    await expect(fetchButton(page)).toBeVisible({ timeout: 2_500 });
    await fetchButton(page).click();
    await expect(photoSlot(page).getByRole("status")).toHaveText(/ 2$/);
    await expect(photoSlot(page).getByRole("status")).toHaveText("找到 1 位，1 位没有照片", { timeout: 10_000 });
    await expect(photoSlot(page)).toHaveCount(0, { timeout: 9_000 });
    await page.waitForTimeout(500);
    await expect(fetchButton(page)).toHaveCount(0);
    await shot(page, "actor-photos-second-run-gone");
  });

  test(`U12 the tools row with a search and a selection at ${width}x${viewport.height}`, async ({ page }) => {
    test.setTimeout(120_000);
    await openActors(page, viewport, "&actorPhotoDelayMs=8000");
    await selectWithSearch(page);
    await expectToolsRow(page, "idle", viewport, true);
    await shot(page, "actor-photos-selection-before");
    await fetchButton(page).click();
    await expectToolsRow(page, "running", viewport, true);
    await shot(page, "actor-photos-selection-running");
    await page.getByRole("button", { name: "停止", exact: true }).click();
    await expect(photoSlot(page)).toHaveCount(0);
    await expect(fetchButton(page)).toBeVisible({ timeout: 1_500 });
    await expectToolsRow(page, "idle", viewport, true);
  });

  for (const [end, text] of [["done", "找到 2 位，1 位没有照片"], ["closed", "JavDB 暂时限制访问，其余 2 位请稍后再试"], ["failed", "来源暂时无法访问，已停止"]] as const) {
    test(`U12 the tools row with a selection and the end text ${end} at ${width}x${viewport.height}`, async ({ page }) => {
      test.setTimeout(90_000);
      await openActors(page, viewport, `&actorPhotoDelayMs=120${end === "done" ? "" : `&actorPhotos=${end}`}`);
      await selectWithSearch(page);
      await fetchButton(page).click();
      const status = photoSlot(page).getByRole("status");
      await expect(status).toHaveText(text, { timeout: 10_000 });
      await expect(status).toHaveAttribute("title", text);
      await expectToolsRow(page, "notice", viewport, true);
      await shot(page, `actor-photos-selection-${end}`);
    });
  }

  test(`APH actor photos closed JavDB door at ${width}x${viewport.height}`, async ({ page }) => {
    test.setTimeout(90_000);
    await openActors(page, viewport, "&actorPhotos=closed&actorPhotoDelayMs=120");
    await fetchButton(page).click();
    await expect(photoSlot(page).getByRole("status")).toHaveText("JavDB 暂时限制访问，其余 2 位请稍后再试", { timeout: 10_000 });
    await expect(actorRow(page, 104).locator(".mp-lib-avatar")).toHaveAttribute("data-photo-source", "photo");
    await expect(actorRow(page, 108).locator(".mp-lib-avatar")).toHaveAttribute("data-photo-source", "letter");
    await expect(actorRow(page, 112).locator(".mp-lib-avatar")).toHaveAttribute("data-photo-source", "letter");
    await shot(page, "actor-photos-closed");
    // The end text clears after 6 s and the button stays because those actors still miss a photo.
    await expect(fetchButton(page)).toBeVisible({ timeout: 9_000 });
    await expect(photoSlot(page).getByRole("status")).toHaveCount(0);
  });
}
