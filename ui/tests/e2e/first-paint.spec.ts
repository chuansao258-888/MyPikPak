import { expect, test } from "@playwright/test";

test("fp_no_suspense_blank_on_first_visit", async ({ page }) => {
  for (const width of [1440, 980]) {
    await page.setViewportSize({ width, height: width === 980 ? 700 : 900 });
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/?scenario=m4-writes&chrome=hidden&delayMs=1200&noPreload=1");
    await page.getByRole("button", { name: "使用 Google 登录" }).click();
    await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
    const frameState = await page.evaluate(() => new Promise<{ files: boolean; target: boolean }>((resolve) => {
      const nav = document.querySelector<HTMLElement>('nav button[aria-label="回收站"], nav button');
      const trash = [...document.querySelectorAll<HTMLElement>("nav button")].find((button) => button.textContent?.trim() === "回收站");
      (trash ?? nav)?.click();
      requestAnimationFrame(() => resolve({
        files: Boolean(document.querySelector(".mp-files-keepalive")),
        target: Boolean(document.querySelector('[data-page-shell="回收站"], .mp-trash-keepalive [data-page]')),
      }));
    }));
    expect(frameState.files).toBe(true);
    expect(frameState.target).toBe(true);
  }
});

test("fp_cached_thumbnails_render_without_fade", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("/?scenario=pagination&chrome=hidden&delayMs=0&driveTest=1");
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  const folder = page.getByRole("option", { name: /旅行照片/ });
  await folder.dblclick();
  const image = page.locator(".mp-file-row-thumb-img, .mp-file-card-thumb-img").first();
  await expect(image).toBeVisible();
  await expect.poll(() => image.evaluate((node: HTMLImageElement) => node.complete && node.naturalWidth > 0)).toBe(true);
  await page.getByRole("button", { name: "返回上一级" }).click();
  await expect(folder).toBeVisible();
  await folder.dblclick();
  const cachedImage = page.locator(".mp-file-row-thumb-img.is-cached, .mp-file-card-thumb-img.is-cached").first();
  await expect(cachedImage).toBeVisible();
  await expect(cachedImage).not.toHaveClass(/mp-thumb-fade-in/);
});

test("fp_preloaded_page_renders_without_shell", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  for (const visit of [
    { scenario: "m7b", pages: ["回收站", "我的分享", "传输"] },
    { scenario: "history-list", pages: ["播放历史"] },
  ]) {
    await page.goto(`/?scenario=${visit.scenario}&chrome=hidden&delayMs=0`);
    await page.getByRole("button", { name: "使用 Google 登录" }).click();
    await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
    await page.waitForTimeout(2_500);
    for (const title of visit.pages) {
      const frame = await page.evaluate((pageTitle) => new Promise<{ shells: number; heading: boolean }>((resolve) => {
        const navButton = [...document.querySelectorAll<HTMLElement>("nav button")]
          // The number behind 传输 counts its running tasks.
          .find((button) => button.textContent?.trim().replace(/\d+$/, "") === pageTitle);
        if (!navButton) throw new Error(`no entry ${pageTitle} in the sidebar`);
        navButton.click();
        requestAnimationFrame(() => {
          const heading = [...document.querySelectorAll<HTMLElement>('h1, [role="heading"]')]
            .some((node) => node.textContent?.trim() === pageTitle && node.getBoundingClientRect().width > 0);
          resolve({ shells: document.querySelectorAll("[data-page-shell]").length, heading });
        });
      }), title);
      expect(frame.shells, `${title} should render the resolved page without a shell`).toBe(0);
      expect(frame.heading, `${title} heading should be present on the next frame`).toBe(true);
    }
  }
});
