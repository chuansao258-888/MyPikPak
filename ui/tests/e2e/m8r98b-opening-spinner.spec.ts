import { expect, test, type Locator, type Page } from "@playwright/test";

async function signInWithMedia(page: Page, extraQuery = "") {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto(`/?scenario=m7a&chrome=hidden&delayMs=0&mediaPlayback=1${extraQuery}`);
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
}

const spinnerIn = (row: Locator) => row.getByRole("status", { name: "正在打开" });

test("R98b-2 the clicked row shows the ring until the host reports the player revealed", async ({ page }) => {
  await signInWithMedia(page, "&mediaDelayMs=500");
  const list = page.getByRole("listbox", { name: "文件与文件夹列表" });
  const video = list.getByRole("option", { name: /海边日记\.mp4/ });
  await expect(video).toBeVisible();

  // Before the click: no ring on the row.
  await expect(spinnerIn(video)).toHaveCount(0);

  await video.dblclick();

  // From the click, the row carries the R96c ring while the open is in flight.
  await expect(spinnerIn(video)).toBeVisible();

  // The host (preview seam replays the desktop feedback channel) reveals the
  // player window shortly after the open resolves: the ring goes away.
  await expect(spinnerIn(video)).toHaveCount(0);

  // Non-blocking: selection still works for other rows afterwards.
  const doc = list.getByRole("option", { name: /拍摄清单\.pdf/ });
  await doc.scrollIntoViewIfNeeded();
  await doc.click();
  await expect(doc).toHaveAttribute("aria-selected", "true");
});

test("R98b-2 the ring clears when the open fails", async ({ page }) => {
  await signInWithMedia(page, "&mediaDelayMs=400&mediaFail=1");
  const list = page.getByRole("listbox", { name: "文件与文件夹列表" });
  const video = list.getByRole("option", { name: /海边日记\.mp4/ });
  await video.dblclick();
  await expect(spinnerIn(video)).toBeVisible();
  await expect(spinnerIn(video)).toHaveCount(0);
});
