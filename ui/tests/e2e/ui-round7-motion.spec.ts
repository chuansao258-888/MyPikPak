import { expect, test, type Page } from "@playwright/test";
import { beginShare, openM6 } from "./m6-helpers";

async function openFiles(page: Page, query = "scenario=normal") {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto(`/?${query}&chrome=hidden&delayMs=0&driveTest=1`);
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("option").first()).toBeVisible();
}

async function animationDurations(locator: ReturnType<Page["locator"]>) {
  return locator.evaluate((node) => node.getAnimations().map((animation) => animation.effect?.getTiming().duration));
}

async function installMotionLog(page: Page) {
  await page.addInitScript(() => {
    const log: { cls: string; duration: unknown }[] = [];
    (window as unknown as { __round7MotionLog: typeof log }).__round7MotionLog = log;
    const original = Element.prototype.animate;
    Element.prototype.animate = function (keyframes, options) {
      log.push({ cls: String((this as HTMLElement).className ?? ""), duration: (options as KeyframeAnimationOptions | undefined)?.duration });
      return original.call(this, keyframes as Keyframe[], options as KeyframeAnimationOptions);
    };
  });
}

test("UI-R55 view toggle stays in the 300 ms spring family", async ({ page }) => {
  await openFiles(page);
  await page.getByRole("button", { name: "列表视图" }).click();
  const list = page.locator(".mp-list-panel");
  await expect(list).toBeVisible();
  await expect.poll(() => animationDurations(list)).toContain(200);
});

test("UI-R55 Select first open and shared mask exit are animated", async ({ page }) => {
  await installMotionLog(page);
  await page.emulateMedia({ reducedMotion: "no-preference" });
  await openM6(page);
  const dialog = await beginShare(page);
  await page.evaluate(() => { delete document.documentElement.dataset.reducedMotion; });
  const select = dialog.getByRole("combobox", { name: "有效期" });
  await select.click();
  const list = page.locator(".mp-select-list");
  await expect(list).toBeVisible();
  const selectLog = await page.evaluate(() => (window as unknown as { __round7MotionLog: { cls: string; duration: unknown }[] }).__round7MotionLog);
  expect(selectLog).toContainEqual(expect.objectContaining({ cls: "mp-select-list", duration: expect.any(Number) }));

  await page.keyboard.press("Escape");
  await expect(list).toHaveCount(0);
  await page.keyboard.press("Escape");
  await expect.poll(() => page.evaluate(() => (window as unknown as { __round7MotionLog: { cls: string; duration: unknown }[] })
    .__round7MotionLog.some((entry) => entry.cls.includes("mp-dialog-mask") && [120, 154].includes(Number(entry.duration))))).toBe(true);
});

test("UI-R55 reduced motion disables chevron transform transitions and quota fill transitions transform", async ({ page }) => {
  await page.goto("/?scenario=quota-normal&chrome=hidden&delayMs=0");
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  const quotaTransition = await page.locator(".mp-sidebar-quota-fill").evaluate((node) => getComputedStyle(node).transition);
  expect(quotaTransition).toContain("transform");
  await page.emulateMedia({ reducedMotion: "reduce" });
  const styles = await page.evaluate(() => {
    const sort = document.querySelector<HTMLElement>(".mp-sort-trigger svg")!;
    return { sortDuration: getComputedStyle(sort).transitionDuration };
  });
  expect(styles.sortDuration).toBe("0s");
});

test("UI-R55 native DriveDetails close does not swallow an immediate search submit", async ({ page }) => {
  await installMotionLog(page);
  await openFiles(page, "scenario=m7a&mediaPlayback=1");
  const tile = page.getByRole("option").first();
  await tile.press("Shift+F10");
  await page.getByRole("menuitem", { name: "详细信息" }).click();
  const dialog = page.locator("dialog[data-dialog='file-detail']");
  await expect(dialog).toBeVisible();
  await page.keyboard.press("Escape");
  await expect.poll(() => page.evaluate(() => (window as unknown as { __round7MotionLog: { cls: string; duration: unknown }[] })
    .__round7MotionLog.some((entry) => entry.cls.includes("mp-dialog") && entry.duration === 154))).toBe(true);
  const searchField = page.getByRole("textbox", { name: "搜索云盘文件、文件夹" });
  await searchField.focus();
  await searchField.fill("灯塔");
  await searchField.press("Enter");
  await expect(page.getByRole("heading", { name: "“灯塔” 的搜索结果" })).toBeVisible();
  await expect(dialog).toBeHidden();
});

test("UI-R51 DownloadConfirm reopens during its exit and keeps destination change actionable", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "no-preference" });
  await openFiles(page);
  await page.getByRole("option", { name: /海边日记.mp4/ }).click();
  const trigger = page.getByRole("button", { name: "下载到 PC" });
  await trigger.click();
  const dialog = page.getByRole("dialog", { name: "下载到 PC" });
  await expect(dialog).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(trigger).toBeFocused();
  await page.waitForTimeout(50);
  await trigger.click();
  await dialog.getByRole("button", { name: "更改" }).click();
  await expect(dialog.getByRole("status")).toHaveText("桌面");
});
