import { expect, test, type Locator, type Page } from "@playwright/test";

async function signInWithMedia(page: Page, extraQuery = "") {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto(`/?scenario=m7a&chrome=hidden&delayMs=0&mediaPlayback=1${extraQuery}`);
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
}

const spinnerIn = (row: Locator) => row.getByRole("status", { name: "正在打开" });
// VWR-B23-1 removed the row ring that M8-R96c / M8-R98b-2 painted; both spellings are watched.
const anyRing = (page: Page) => page.locator('[data-testid="media-opening-spinner"], [role="status"][aria-label="正在打开"]');

// VWR-B23-1 supersedes M8-R98b-2: a media open never paints a ring on its list row
// (useWorkspaceFeedback.ts:102 ignores the host's player_window_opened feedback; the contract is
// locked by ui/tests/unit/media-open-no-spinner.test.tsx). The open stays non-blocking.
test("R98b-2 / VWR-B23-1 the clicked row shows no ring, before, during and after the host reveal", async ({ page }) => {
  await signInWithMedia(page, "&mediaDelayMs=500");
  const list = page.getByRole("listbox", { name: "文件与文件夹列表" });
  const video = list.getByRole("option", { name: /海边日记\.mp4/ });
  await expect(video).toBeVisible();

  // Before the click: no ring on the row.
  await expect(spinnerIn(video)).toHaveCount(0);
  await expect(anyRing(page)).toHaveCount(0);

  await video.dblclick();
  // The open is in flight (the seam resolves it after 500 ms and replays the host's reveal
  // feedback 60 ms later); the row shows no ring at any point across that window.
  await expect.poll(() => page.evaluate(() => window.previewPlaybackOpens?.length ?? 0)).toBe(1);
  for (let sample = 0; sample < 12; sample++) {
    await expect(spinnerIn(video)).toHaveCount(0);
    await expect(anyRing(page)).toHaveCount(0);
    await page.waitForTimeout(60);
  }
  await expect(spinnerIn(video)).toHaveCount(0);

  // Non-blocking: selection still works for other rows afterwards.
  const doc = list.getByRole("option", { name: /拍摄清单\.pdf/ });
  await doc.scrollIntoViewIfNeeded();
  await doc.click();
  await expect(doc).toHaveAttribute("aria-selected", "true");
});

test("R98b-2 / VWR-B23-1 no ring appears when the open fails", async ({ page }) => {
  await signInWithMedia(page, "&mediaDelayMs=400&mediaFail=1");
  const list = page.getByRole("listbox", { name: "文件与文件夹列表" });
  const video = list.getByRole("option", { name: /海边日记\.mp4/ });
  await video.dblclick();
  for (let sample = 0; sample < 4; sample++) {
    await expect(spinnerIn(video)).toHaveCount(0);
    await expect(anyRing(page)).toHaveCount(0);
    await page.waitForTimeout(60);
  }
  // The failed open surfaces in the notice channel instead of a row ring.
  const notice = page.getByText("媒体不可用或已被删除");
  await expect(notice).toHaveCount(1);
  await expect(notice).toBeVisible();
  await expect(spinnerIn(video)).toHaveCount(0);
});
