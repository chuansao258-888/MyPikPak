import { expect, test, type Page } from "@playwright/test";
import { openNav, signInAt } from "./helpers/lc15-pages";

async function wheelAndAssert(page: Page, label: string, ticks: number, dy: number, gap = 50) {
  const box = await page.evaluate(() => {
    const el = [...document.querySelectorAll<HTMLElement>(".mp-content-scroll")]
      .find((node) => node.clientHeight > 0 && node.scrollHeight > node.clientHeight + 4);
    if (!el) return null;
    const r = el.getBoundingClientRect();
    const w = window as unknown as { lc143Log: number[]; lc143El: HTMLElement };
    w.lc143El = el;
    w.lc143Log = [];
    const tick = () => {
      w.lc143Log.push(Math.round(el.scrollTop));
      if (w.lc143Log.length < 1500) requestAnimationFrame(tick);
    };
    tick();
    return { x: r.left + r.width / 2, y: r.top + r.height / 2, start: el.scrollTop };
  });
  expect(box, `${label}: scroller exists`).not.toBeNull();
  await page.mouse.move(box!.x, box!.y);
  for (let i = 0; i < ticks; i += 1) {
    await page.mouse.wheel(0, dy);
    await page.waitForTimeout(gap);
  }
  await page.waitForTimeout(350);
  const result = await page.evaluate(() => {
    const w = window as unknown as { lc143Log: number[]; lc143El: HTMLElement };
    let jumpsBack = 0;
    let worst = 0;
    for (let i = 1; i < w.lc143Log.length; i += 1) {
      const d = w.lc143Log[i]! - w.lc143Log[i - 1]!;
      if (d < -1) {
        jumpsBack += 1;
        worst = Math.min(worst, d);
      }
    }
    return {
      end: Math.round(w.lc143El.scrollTop),
      max: w.lc143El.scrollHeight - w.lc143El.clientHeight,
      jumpsBack,
      worst,
    };
  });
  const expected = Math.min(box!.start + ticks * dy, result.max);
  expect(result.jumpsBack, `${label}: no step back (worst=${result.worst})`).toBe(0);
  expect(result.end, `${label}: end reached full wheel distance`).toBeGreaterThanOrEqual(expected - 3);
}

for (const delay of [0, 150]) {
  test(`lc143 user wheel wins on return with delayMs=${delay}`, async ({ page }) => {
    test.setTimeout(38_000);
    await signInAt(page, 1440, "m7a", `&delayMs=${delay}`);
    await page.setViewportSize({ width: 1440, height: 420 });
    await openNav(page, "最近添加");
    await page.getByRole("button", { name: "列表视图" }).click();
    await expect(page.getByRole("option").first()).toBeVisible();
    await page.waitForTimeout(delay === 0 ? 400 : 1200);
    await page.evaluate(() => {
      document.querySelectorAll(".mp-content-scroll").forEach((el) => { el.scrollTop = 120; });
    });
    await page.waitForTimeout(120);

    // Return to 最近添加 from 全部文件 and 已加星标, turning the wheel immediately.
    for (const via of ["全部文件", "已加星标"]) {
      await openNav(page, via);
      await page.waitForTimeout(250);
      await openNav(page, "最近添加");
      await page.waitForTimeout(40);
      await wheelAndAssert(page, `delay ${delay} 最近添加 back from ${via}`, 6, 60, 45);
      await page.evaluate(() => {
        document.querySelectorAll(".mp-content-scroll").forEach((el) => { el.scrollTop = 120; });
      });
      await page.waitForTimeout(100);
    }

    // Also verify returning to 已加星标 and 全部文件.
    await openNav(page, "已加星标");
    await page.waitForTimeout(300);
    await page.evaluate(() => {
      document.querySelectorAll(".mp-content-scroll").forEach((el) => { el.scrollTop = 120; });
    });
    await page.waitForTimeout(100);
    await openNav(page, "全部文件");
    await page.waitForTimeout(250);
    await openNav(page, "已加星标");
    await page.waitForTimeout(40);
    await wheelAndAssert(page, `delay ${delay} 已加星标 back from 全部文件`, 5, 60, 45);

    await openNav(page, "全部文件");
    await page.waitForTimeout(40);
    await wheelAndAssert(page, `delay ${delay} 全部文件 back from 已加星标`, 5, 60, 45);
  });
}

test("lc143 without a wheel turn, returning keeps the saved position", async ({ page }) => {
  test.setTimeout(30_000);
  await signInAt(page, 1440, "m7a", "&delayMs=0");
  await page.setViewportSize({ width: 1440, height: 420 });
  await openNav(page, "最近添加");
  await page.getByRole("button", { name: "列表视图" }).click();
  await expect(page.getByRole("option").first()).toBeVisible();
  await page.waitForTimeout(500);
  await page.evaluate(() => {
    document.querySelectorAll(".mp-content-scroll").forEach((el) => { el.scrollTop = 240; });
  });
  await page.waitForTimeout(150);
  await openNav(page, "传输");
  await page.waitForTimeout(300);
  await openNav(page, "最近添加");
  await page.waitForTimeout(400);
  const top = await page.evaluate(() => {
    const el = [...document.querySelectorAll<HTMLElement>(".mp-content-scroll")]
      .find((node) => node.clientHeight > 0 && node.scrollHeight > node.clientHeight + 4);
    return el ? Math.round(el.scrollTop) : -1;
  });
  expect(top).toBe(240);
});
