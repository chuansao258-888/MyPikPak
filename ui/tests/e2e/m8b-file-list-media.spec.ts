import { expect, test, type Page } from "@playwright/test";

async function signInWithMedia(page: Page, scenario = "m7a", extraQuery = "") {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto(`/?scenario=${scenario}&chrome=hidden&delayMs=0&mediaPlayback=1${extraQuery}`);
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
}

async function clearPreviewOpens(page: Page) {
  await page.evaluate(() => {
    if (window.previewPlaybackOpens) window.previewPlaybackOpens.length = 0;
  });
}

test("files page opens video and audio via double click, Enter, and context menu; a document opens its card", async ({ page }) => {
  await signInWithMedia(page);
  const list = page.getByRole("listbox", { name: "文件与文件夹列表" });

  // Double click video
  const video1 = list.getByRole("option", { name: /海边日记\.mp4/ });
  await expect(video1).toBeVisible();
  await video1.dblclick();
  await expect.poll(() => page.evaluate(() => window.previewPlaybackOpens)).toEqual([
    { entryId: "fixture-video-1", expectedSessionId: "fixture-session-1" },
  ]);

  // Enter on video
  await clearPreviewOpens(page);
  await video1.focus();
  await page.keyboard.press("Enter");
  await expect.poll(() => page.evaluate(() => window.previewPlaybackOpens)).toEqual([
    { entryId: "fixture-video-1", expectedSessionId: "fixture-session-1" },
  ]);

  // Context menu "打开" on video
  await clearPreviewOpens(page);
  await video1.click({ button: "right" });
  const openMenuItem = page.getByRole("menuitem", { name: "打开" });
  await expect(openMenuItem).toBeVisible();
  await openMenuItem.click();
  await expect.poll(() => page.evaluate(() => window.previewPlaybackOpens)).toEqual([
    { entryId: "fixture-video-1", expectedSessionId: "fixture-session-1" },
  ]);

  // Audio via double click
  await clearPreviewOpens(page);
  const audio = list.getByRole("option", { name: /海浪环境声\.mp3/ });
  await audio.scrollIntoViewIfNeeded();
  await audio.dblclick();
  await expect.poll(() => page.evaluate(() => window.previewPlaybackOpens)).toEqual([
    { entryId: "fixture-audio-1", expectedSessionId: "fixture-session-1" },
  ]);

  // LC-41: a file without a preview opens too; the viewer shows its card.
  await clearPreviewOpens(page);
  const doc = list.getByRole("option", { name: /拍摄清单\.pdf/ });
  await doc.scrollIntoViewIfNeeded();
  await doc.dblclick();
  const opened = [{ entryId: await doc.getAttribute("data-entry-id"), expectedSessionId: "fixture-session-1" }];
  await expect.poll(() => page.evaluate(() => window.previewPlaybackOpens)).toEqual(opened);
  await doc.click({ button: "right" });
  await expect(page.getByRole("menu", { name: "条目操作" })).toBeVisible();
  await expect(page.getByRole("menuitem", { name: "打开" })).toBeVisible();
  await page.keyboard.press("Escape");
  expect(await page.evaluate(() => window.previewPlaybackOpens)).toEqual(opened);
});

test("recent and starred facets open video and image media", async ({ page }) => {
  await signInWithMedia(page);
  const nav = page.getByRole("navigation", { name: "主导航" });
  const list = page.getByRole("listbox", { name: "文件与文件夹列表" });

  // Recent facet: open video
  await nav.getByRole("button", { name: "最近添加" }).click();
  await expect(page.getByRole("heading", { name: "最近添加" })).toBeVisible();
  await list.getByRole("option", { name: /海边日记\.mp4/ }).dblclick();
  await expect.poll(() => page.evaluate(() => window.previewPlaybackOpens)).toEqual([
    { entryId: "fixture-video-1", expectedSessionId: "fixture-session-1" },
  ]);

  // Starred facet: open image
  await clearPreviewOpens(page);
  await nav.getByRole("button", { name: "已加星标" }).click();
  await expect(page.getByRole("heading", { name: "已加星标" })).toBeVisible();
  await list.getByRole("option", { name: /海湾清晨\.jpg/ }).dblclick();
  await expect.poll(() => page.evaluate(() => window.previewPlaybackOpens)).toEqual([
    { entryId: "travel-img-1", expectedSessionId: "fixture-session-1" },
  ]);
});

test("failing open shows notice once, keeps list usable, and returns keyboard focus", async ({ page }) => {
  await signInWithMedia(page, "m7a", "&mediaFail=1");
  const list = page.getByRole("listbox", { name: "文件与文件夹列表" });
  const video1 = list.getByRole("option", { name: /海边日记\.mp4/ });

  await expect(video1).toBeVisible();
  await video1.focus();
  await page.keyboard.press("Enter");

  const notice = page.getByText("媒体不可用或已被删除");
  await expect(notice).toHaveCount(1);
  await expect(notice).toBeVisible();
  await expect(video1).toBeFocused();

  // Context menu "打开" -> closes menu, shows notice, returns focus to item
  await video1.click({ button: "right" });
  await page.getByRole("menuitem", { name: "打开" }).click();
  await expect(video1).toBeFocused();

  // List remains usable (can select another item)
  const doc = list.getByRole("option", { name: /拍摄清单\.pdf/ });
  await doc.click();
  await expect(doc).toHaveAttribute("aria-selected", "true");
});
