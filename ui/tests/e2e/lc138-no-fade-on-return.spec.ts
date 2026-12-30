import { expect, test } from "@playwright/test";
import { openNav } from "./helpers/lc15-pages";

// LC-138: returning to 全部文件 from another page never fades already-loaded
// thumbnails or folder preview tiles back in.
test("lc138 returning to files never fades thumbnails below opacity 1", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.clock.setFixedTime(new Date("2026-11-22T20:00:00+08:00"));
  // Do NOT reduce motion here: we want to verify the fade animation does not replay.
  await page.goto("/?scenario=m7a&chrome=hidden&delayMs=0", { timeout: 15_000 });
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();

  const imgs = page.locator(".mp-files-keepalive img");
  await expect(imgs.first()).toBeVisible();
  await page.evaluate(async () => {
    const nodes = Array.from(document.querySelectorAll<HTMLImageElement>(".mp-files-keepalive img"));
    await Promise.all(nodes.map((img) => img.complete ? Promise.resolve() : new Promise((r) => {
      img.addEventListener("load", r, { once: true });
      img.addEventListener("error", r, { once: true });
    })));
  });
  // Wait for any initial fade-in animation to finish and settle.
  await page.waitForTimeout(300);

  await openNav(page, "传输");
  await expect(page.getByRole("heading", { name: "传输", exact: true })).toBeVisible();

  // Start sampling opacity right before switching back to 全部文件.
  const sampler = page.evaluate(() => new Promise<{ min: number; samples: string[] }>((resolve) => {
    const samples: string[] = [];
    let min = 1;
    const end = performance.now() + 300;
    const tick = () => {
      const nodes = document.querySelectorAll<HTMLImageElement>(".mp-files-keepalive img");
      for (const img of nodes) {
        const rect = img.getBoundingClientRect();
        if (rect.width <= 0 || rect.height <= 0) continue;
        const opacity = Number(getComputedStyle(img).opacity);
        if (opacity < min) {
          min = opacity;
          samples.push(`${img.className}: opacity=${opacity.toFixed(3)}`);
        }
      }
      if (performance.now() < end) requestAnimationFrame(tick);
      else resolve({ min, samples });
    };
    requestAnimationFrame(tick);
  }));

  await openNav(page, "全部文件");
  const result = await sampler;
  expect(result.min, `images faded below 1 on return: ${result.samples.join(", ")}`).toBe(1);
});
