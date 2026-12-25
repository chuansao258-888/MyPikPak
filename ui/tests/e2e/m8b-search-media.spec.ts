import { expect, test, type Page } from "@playwright/test";

async function signInWithMedia(page: Page, extraQuery = "") {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto(`/?scenario=m7a&chrome=hidden&delayMs=0&mediaPlayback=1${extraQuery}`);
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
}

async function submitSearch(page: Page, keyword: string) {
  const field = page.getByRole("textbox", { name: "搜索云盘文件、文件夹" });
  await field.fill(keyword);
  await page.keyboard.press("Enter");
  await expect(page.getByRole("heading", { name: `“${keyword}” 的搜索结果` })).toBeVisible();
}

async function clearPreviewOpens(page: Page) {
  await page.evaluate(() => {
    if (window.previewPlaybackOpens) window.previewPlaybackOpens.length = 0;
  });
}

test("search results open video, audio, and image via onOpenMedia; a document opens its card and folder navigates", async ({ page }) => {
  await signInWithMedia(page);

  // Double click video -> previewPlaybackOpens has right id
  await submitSearch(page, "海边");
  const video = page.getByRole("option", { name: /海边日记\.mp4/ });
  await expect(video).toBeVisible();
  await video.dblclick();
  await expect.poll(() => page.evaluate(() => window.previewPlaybackOpens)).toEqual([
    { entryId: "fixture-video-1", expectedSessionId: "fixture-session-1" },
  ]);

  // Details remain reachable for media file via existing toolbar button
  await video.click();
  await page.getByRole("button", { name: "详细信息" }).click();
  await expect(page.getByRole("dialog")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(page.getByRole("dialog")).toHaveCount(0);

  // Enter on audio -> previewPlaybackOpens has right id
  await clearPreviewOpens(page);
  await submitSearch(page, "海浪");
  const audio = page.getByRole("option", { name: /海浪环境声\.mp3/ });
  await expect(audio).toBeVisible();
  await audio.focus();
  await page.keyboard.press("Enter");
  await expect.poll(() => page.evaluate(() => window.previewPlaybackOpens)).toEqual([
    { entryId: "fixture-audio-1", expectedSessionId: "fixture-session-1" },
  ]);

  // Double click image -> previewPlaybackOpens has right id
  await clearPreviewOpens(page);
  await submitSearch(page, "海岸日出");
  const image = page.getByRole("option", { name: /海岸日出\.jpg/ });
  await expect(image).toBeVisible();
  await image.dblclick();
  await expect.poll(() => page.evaluate(() => window.previewPlaybackOpens)).toEqual([
    { entryId: "fixture-image-1", expectedSessionId: "fixture-session-1" },
  ]);

  // LC-41: a file without a preview opens too; the viewer shows its card.
  await clearPreviewOpens(page);
  await submitSearch(page, "拍摄清单");
  const doc = page.getByRole("option", { name: /拍摄清单\.pdf/ });
  await expect(doc).toBeVisible();
  const docId = await doc.getAttribute("data-entry-id");
  expect(docId).toMatch(/^fixture-/);
  await doc.dblclick();
  await expect.poll(() => page.evaluate(() => window.previewPlaybackOpens)).toEqual([
    { entryId: docId, expectedSessionId: "fixture-session-1" },
  ]);
  await expect(page.getByRole("dialog")).toHaveCount(0);

  // R58-E ruling: a FOLDER hit opens the folder itself (not its parent), so the folder's own
  // heading is shown and no media playback is requested.
  await clearPreviewOpens(page);
  await submitSearch(page, "旅行照片");
  const folder = page.getByRole("option", { name: /旅行照片/ });
  await expect(folder).toBeVisible();
  await folder.dblclick();
  await expect(page.getByRole("heading", { name: "旅行照片" })).toBeVisible();
  expect(await page.evaluate(() => window.previewPlaybackOpens)).toEqual([]);
});

test("failing media open in search results shows notice once and returns focus", async ({ page }) => {
  await signInWithMedia(page, "&mediaFail=1");
  await submitSearch(page, "海边");

  const video = page.getByRole("option", { name: /海边日记\.mp4/ });
  await expect(video).toBeVisible();
  await video.focus();
  await page.keyboard.press("Enter");

  const notice = page.getByText("媒体不可用或已被删除");
  await expect(notice).toHaveCount(1);
  await expect(notice).toBeVisible();
  await expect(video).toBeFocused();
});
