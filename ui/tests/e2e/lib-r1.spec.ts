import { expect, test, type Page } from "@playwright/test";
import { openLibraryImport } from "./helpers/library";

async function enterLibrary(page: Page, width: number): Promise<void> {
  await page.setViewportSize({ width, height: width === 980 ? 720 : 900 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await page.getByRole("button", { name: "影库", exact: true }).click();
  await expect(page.getByRole("heading", { name: "影库", exact: true })).toBeVisible();
}

async function importRoots(page: Page, width: number): Promise<void> {
  await openLibraryImport(page, width);
  const dialog = page.getByRole("dialog", { name: "导入到影库" });
  await expect(dialog).toBeVisible();
  await dialog.getByRole("button", { name: "选择 影库示例 A" }).click();
  await dialog.getByRole("button", { name: "选择 影库示例 B" }).click();
  await dialog.getByRole("button", { name: "导入", exact: true }).click();
  await expect(page.locator(".mp-work-poster-card").first()).toBeVisible();
}

for (const width of [1440, 980]) {
  test(`lib_r1_1_wall_height_stable_while_scrolling ${width}`, async ({ page }) => {
    const runtimeErrors: string[] = [];
    page.on("pageerror", (error) => runtimeErrors.push(error.stack ?? error.message));
    await page.goto("/?scenario=library&chrome=hidden&delayMs=0", { timeout: 15_000 });
    await enterLibrary(page, width);
    await importRoots(page, width);

    const panel = page.getByTestId("library-content-panel");
    // Let the first measurement and the trailing scroll frame settle.
    await page.waitForTimeout(600);
    const box = await panel.boundingBox();
    await page.mouse.move(box!.x + box!.width / 2, box!.y + Math.min(box!.height * 0.6, 420));

    // Sample scrollHeight/scrollTop on every animation frame while wheeling.
    await page.evaluate(() => {
      const node = document.querySelector('[data-testid="library-content-panel"]') as HTMLElement;
      const sink = { samples: [] as { h: number; t: number }[], stop: false };
      (window as unknown as { __libR1: typeof sink }).__libR1 = sink;
      const tick = () => {
        sink.samples.push({ h: node.scrollHeight, t: node.scrollTop });
        if (!sink.stop) requestAnimationFrame(tick);
      };
      requestAnimationFrame(tick);
    });

    for (let i = 0; i < 15; i += 1) {
      await page.mouse.wheel(0, 240);
      await page.waitForTimeout(30);
    }
    const downEnd = await page.evaluate(() => (window as unknown as { __libR1: { samples: unknown[] } }).__libR1.samples.length);
    for (let i = 0; i < 8; i += 1) {
      await page.mouse.wheel(0, -260);
      await page.waitForTimeout(30);
    }
    const result = await page.evaluate(() => {
      const sink = (window as unknown as { __libR1: { samples: { h: number; t: number }[]; stop: boolean } }).__libR1;
      sink.stop = true;
      return sink.samples;
    });

    // LIB-R1-1: ONE scrollHeight after the first frame — no thumb jump.
    const heights = result.slice(1).map((sample) => sample.h);
    expect(new Set(heights).size, `scrollHeight values: ${[...new Set(heights)].join(",")}`).toBe(1);

    // Scroll only moved the wheel's way: no direction reversals per leg.
    const reversals = (tops: number[], direction: 1 | -1) => {
      let count = 0;
      for (let i = 1; i < tops.length; i += 1) {
        if (direction === 1 ? tops[i]! < tops[i - 1]! - 1 : tops[i]! > tops[i - 1]! + 1) count += 1;
      }
      return count;
    };
    const down = result.slice(0, downEnd).map((sample) => sample.t);
    const up = result.slice(downEnd).map((sample) => sample.t);
    expect(reversals(down, 1), `down scrollTop: ${down.join(",")}`).toBe(0);
    expect(reversals(up, -1), `up scrollTop: ${up.join(",")}`).toBe(0);
    expect(runtimeErrors).toEqual([]);
  });
}

for (const width of [1440, 980]) {
  test(`lib_r1_2_cover_opens_viewer ${width}`, async ({ page }) => {
    const runtimeErrors: string[] = [];
    page.on("pageerror", (error) => runtimeErrors.push(error.stack ?? error.message));
    // mediaPlayback=1 wires the preview playback port so opens are observable.
    await page.goto("/?scenario=library&chrome=hidden&delayMs=0&mediaPlayback=1", { timeout: 15_000 });
    await enterLibrary(page, width);
    await importRoots(page, width);

    const panel = page.getByTestId("library-content-panel");
    // Work 01 (the oldest) is at the bottom of the added-sort wall.
    await panel.evaluate((node) => { node.scrollTop = node.scrollHeight; });
    await page.waitForTimeout(400);
    const card = page.locator('.mp-work-poster-card[data-work-id="lib-work-01"]');
    await card.scrollIntoViewIfNeeded();
    await page.waitForTimeout(200);
    await card.locator(".mp-work-poster-title").dblclick();
    // LUR2-4: the work page is identified by its real path (the old 返回作品列表
    // button is gone).
    await expect(panel.getByRole("navigation", { name: "面包屑" })).toBeVisible();

    const coverButton = panel.getByRole("button", { name: "查看封面" });
    await expect(coverButton).toBeVisible();
    const coverId = await coverButton.getAttribute("data-work-thumbnail");
    expect(coverId).toBe("lib-work-01-cover");
    await coverButton.click();
    await expect.poll(async () => page.evaluate(
      () => ((window as unknown as { previewPlaybackOpens?: { entryId: string }[] }).previewPlaybackOpens ?? []).map((open) => open.entryId),
    )).toContain(coverId);
    expect(runtimeErrors).toEqual([]);
  });
}
