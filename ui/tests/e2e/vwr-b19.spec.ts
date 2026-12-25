import { expect, test, type Page } from "@playwright/test";

const width = Number(process.env.MYPIKPAK_E2E_WIDTH ?? 1440);

async function subtitleMenu(page: Page) {
  await expect(page.getByRole("main", { name: "视频播放器" })).toBeVisible();
  await page.getByRole("button", { name: "字幕", exact: true }).click();
  return page.getByRole("dialog", { name: "播放设置" });
}

async function signIn(page: Page, scenario: string) {
  await page.setViewportSize({ width, height: 900 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto(`/?scenario=${scenario}&chrome=hidden&delayMs=0&mediaPlayback=1&subtitlePreview=1`);
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
}

test("VWR-B19 subtitle menu groups, selection and oversized notice", async ({ page }) => {
  await page.setViewportSize({ width, height: 720 });
  await page.goto("/viewer.html?scenario=player-subtitle-auto");
  const dialog = await subtitleMenu(page);
  await expect(dialog).toBeVisible();

  for (const group of ["内嵌", "同目录", "字幕库", "本地文件"]) {
    await expect(dialog.getByRole("group", { name: group })).toBeVisible();
  }
  await expect(dialog.getByRole("radio", { name: "简体中文.srt" })).toBeChecked();
  await expect(dialog.getByText("字幕文件超过 2 MB")).toBeVisible();

  await dialog.getByRole("radio", { name: "关闭字幕" }).click();
  await expect(dialog.getByRole("radio", { name: "关闭字幕" })).toBeChecked();
});

test("vwr_b19_every_entry_point", async ({ page }) => {
  async function verifyOpen(open: () => Promise<void>, entryId: string) {
    const popupPromise = page.waitForEvent("popup");
    await open();
    const viewer = await popupPromise;
    await viewer.setViewportSize({ width, height: 900 });
    await expect(viewer).toHaveURL(new RegExp(`[?&]entryId=${entryId}(?:&|$)`));
    const dialog = await subtitleMenu(viewer);
    await expect(dialog.getByRole("radio", { name: "简体中文.srt" })).toBeChecked();
    await expect.poll(() => page.evaluate(() => window.previewPlaybackOpens?.at(-1)?.entryId)).toBe(entryId);
    await viewer.close();
  }

  await signIn(page, "m7a");
  const video = () => page.getByRole("option", { name: /海边日记\.mp4/ });
  await test.step("Files", () => verifyOpen(() => video().dblclick(), "fixture-video-1"));
  await test.step("Search", async () => {
    const field = page.getByRole("textbox", { name: "搜索云盘文件、文件夹" });
    await field.fill("海边");
    await field.press("Enter");
    await expect(page.getByRole("heading", { name: "“海边” 的搜索结果" })).toBeVisible();
    await verifyOpen(() => video().dblclick(), "fixture-video-1");
  });
  await test.step("Collections", async () => {
    await video().click({ button: "right" });
    await page.getByRole("menuitem", { name: "加入片单" }).click();
    await page.getByRole("menuitem", { name: "选择片单…" }).click();
    const picker = page.getByRole("dialog", { name: "加入片单" });
    await picker.getByRole("textbox", { name: "新片单名称" }).fill("字幕验证");
    await picker.getByRole("button", { name: "新建片单" }).click();
    await picker.getByRole("button", { name: "完成" }).click();
    await page.getByRole("button", { name: "影库", exact: true }).click();
    await page.getByRole("button", { name: "片单", exact: true }).click();
    if (width <= 1024) await page.getByRole("button", { name: "显示片单树（Ctrl+Shift+B）" }).click();
    await page.getByRole("region", { name: "片单树" }).getByRole("button", { name: "字幕验证", exact: true }).click();
    await verifyOpen(() => video().dblclick(), "fixture-video-1");
  });
  await test.step("History", async () => {
    await signIn(page, "history-list");
    await page.getByRole("button", { name: "播放历史" }).click();
    const row = page.locator('[data-entry-id="hist-3"]');
    await row.hover();
    await verifyOpen(() => row.getByRole("button", { name: "继续播放", exact: true }).click(), "hist-3");
  });
});

test("vwr_b19_subtitle_visible_within_800ms (preview recording port)", async ({ page }) => {
  await page.setViewportSize({ width, height: 900 });
  await page.goto("/viewer.html?scenario=player-subtitle-auto");
  const dialog = await subtitleMenu(page);
  await expect(dialog.getByRole("radio", { name: "简体中文.srt" })).toBeChecked();
  const elapsed = await page.evaluate(() => {
    const frame = performance.getEntriesByName("preview-first-frame")[0];
    const selected = performance.getEntriesByName("preview-subtitle-auto-selected")[0];
    return frame && selected ? selected.startTime - frame.startTime : -1;
  });
  console.log(`vwr_b19_subtitle_visible_within_800ms preview_elapsed_ms=${elapsed.toFixed(1)} viewport=${width}`);
  expect(elapsed).toBeGreaterThanOrEqual(0);
  expect(elapsed).toBeLessThanOrEqual(800);
});
