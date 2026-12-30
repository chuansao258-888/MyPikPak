import { expect, test, type Page } from "@playwright/test";
import { confirmScrapeOptions, openLibraryImport } from "./helpers/library";

const segments = ["PC 下载", "本地上传", "云下载", "刮削"];

async function start(page: Page, state: string, width: number) {
  await page.setViewportSize({ width, height: width === 980 ? 720 : 900 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto(`/?scenario=library&scrape=${state}&chrome=hidden&delayMs=0`);
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
}

async function openScrape(page: Page) {
  await page.getByRole("navigation").getByRole("button", { name: /^传输/ }).click();
  await expect(page.locator("[data-page-shell]")).toHaveCount(0);
  await page.locator(".mp-transfer-scope").getByRole("button", { name: "刮削", exact: true }).click();
  await expect(page.locator("[data-page-shell]")).toHaveCount(0);
  await expect(page.locator(".mp-scrape-page")).toBeVisible();
}

async function layout(page: Page) {
  expect(await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth)).toBeLessThanOrEqual(1);
  const small = await page.locator(".mp-scrape-page button, .mp-scrape-page label.mp-checkbox, .mp-content-title-row:visible button").evaluateAll((nodes) => nodes
    .filter((node) => node.getClientRects().length > 0)
    .map((node) => ({ label: node.getAttribute("aria-label") || node.textContent, box: node.getBoundingClientRect().toJSON() }))
    .filter(({ box }) => box.width < 24 || box.height < 24));
  expect(small).toEqual([]);
}

for (const width of [1440, 980]) {
  test(`sct_3_library_notice_choose_leave_restore_write_${width}`, async ({ page }) => {
    await page.setViewportSize({ width, height: width === 980 ? 720 : 900 });
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/?scenario=library&chrome=hidden&delayMs=0");
    await page.getByRole("button", { name: "使用 Google 登录" }).click();
    await page.getByRole("navigation").getByRole("button", { name: "影库", exact: true }).click();
    await openLibraryImport(page, width);
    const dialog = page.getByRole("dialog", { name: "导入到影库" });
    await dialog.getByRole("button", { name: "选择 影库示例 A" }).click();
    await dialog.getByRole("button", { name: "导入", exact: true }).click();
    await expect(page.locator(".mp-toast").getByText(/^发现 \d+ 部作品/)).toBeVisible({ timeout: 12_000 });
    await page.locator(".mp-toast").waitFor({ state: "detached", timeout: 12_000 });
    await page.getByRole("button", { name: "刮削全部未刮削" }).click();
    await confirmScrapeOptions(page);
    // With delayMs=0 the LC-146 end notice (「去选择」) can replace 「正在查找…」(「查看」) right away.
    await expect(page.locator(".mp-toast").getByText(/^查找完成/)).toBeVisible({ timeout: 12_000 });
    await page.locator(".mp-toast").getByRole("button", { name: "去选择", exact: true }).click();
    await expect(page.locator("[data-page-shell]")).toHaveCount(0);
    const list = page.getByRole("listbox", { name: "刮削作品" });
    await page.getByRole("button", { name: /^待选 [1-9]/ }).click();
    await list.getByRole("button", { name: "选择作品" }).first().click();
    const candidates = page.getByRole("dialog", { name: /有 2 部作品，选哪部？/ });
    await candidates.getByRole("radio", { name: /特别版/ }).click();
    await candidates.getByRole("button", { name: "用这部" }).click();
    await page.getByRole("button", { name: /^全部 / }).click();
    const write = page.getByRole("button", { name: /^写入云盘（[1-9]/ });
    await expect(page.getByText(/^查找完成/)).toBeVisible();
    const before = await write.innerText();
    await list.getByRole("button", { name: "不写入" }).first().click();
    await expect(list.getByRole("button", { name: "恢复" })).toHaveCount(1);
    await expect(write).not.toHaveText(before);
    await list.getByRole("button", { name: "恢复" }).click();
    await expect(list.getByRole("button", { name: "恢复" })).toHaveCount(0);
    await expect(write).toHaveText(before);
    await layout(page);
    await write.click();
    await expect(page.getByRole("button", { name: /^已写入 [1-9]/ })).toBeVisible();
  });

  test(`sct_4_stop_dialog_enter_${width}`, async ({ page }) => {
    await start(page, "running", width);
    await openScrape(page);
    // Without a result there is nothing to lose, and 停止 stops at once.
    await expect(page.getByRole("button", { name: /^写入云盘（[1-9]/ })).toBeVisible();
    await page.getByRole("button", { name: "停止", exact: true }).click();
    const dialog = page.getByRole("dialog", { name: "停止查找？" });
    await expect(dialog).toBeVisible();
    await page.keyboard.press("Enter");
    await expect(dialog).toHaveCount(0);
    await expect(page.getByRole("button", { name: "停止", exact: true })).toHaveCount(0);
  });

  test(`sct_4_waiting_groups_stop_writing_${width}`, async ({ page }) => {
    await start(page, "writing", width);
    await openScrape(page);
    await page.getByRole("button", { name: /^写入云盘（25）/ }).click();
    await page.getByRole("listbox", { name: "刮削作品" }).getByRole("option").first().focus();
    await page.keyboard.press("End");
    await expect(page.getByText("等待写入").first()).toBeVisible();
    await page.getByRole("button", { name: "停止写入" }).click();
    await expect(page.getByRole("button", { name: "停止写入" })).toHaveCount(0);
    await expect(page.getByRole("button", { name: /^写入云盘（[1-9]/ })).toBeEnabled();
  });

  test(`sct_5_unfinished_retry_discard_space_${width}`, async ({ page }) => {
    await start(page, "unfinished", width);
    await openScrape(page);
    await expect(page.getByRole("button", { name: "查看空间" })).toBeVisible();
    const rows = page.getByRole("listbox", { name: "刮削作品" }).getByRole("option");
    await expect(rows).toHaveCount(3);
    await rows.nth(0).getByRole("button", { name: "重试" }).click();
    // The written work stays as 已写入, below the unfinished ones.
    await expect(page.getByRole("button", { name: "已写入 1", exact: true })).toBeVisible();
    await expect(rows).toHaveCount(3);
    const discard = rows.getByRole("button", { name: "放弃" });
    await expect(discard).toHaveCount(2);
    await discard.last().click();
    await expect(discard).toHaveCount(1);
    await expect(rows).toHaveCount(2);
  });

  test(`sct_4_space_refusal_${width}`, async ({ page }) => {
    await start(page, "space", width);
    await openScrape(page);
    await page.getByRole("button", { name: "写入云盘（4）" }).click();
    await expect(page.getByRole("button", { name: "查看空间" })).toBeVisible();
    await expect(page.getByRole("button", { name: "重试", exact: true }).first()).toBeVisible();
  });

  test(`sct_8_reload_preserves_waiting_and_left_out_${width}`, async ({ page }) => {
    await start(page, "waiting", width);
    await openScrape(page);
    const list = page.getByRole("listbox", { name: "刮削作品" });
    await list.getByRole("button", { name: "不写入" }).first().click();
    await expect(list.getByRole("button", { name: "恢复" })).toHaveCount(1);
    await page.reload();
    await page.getByRole("button", { name: "使用 Google 登录" }).click();
    await openScrape(page);
    await expect(list.getByRole("button", { name: "恢复" })).toHaveCount(1);
    await expect(page.getByRole("button", { name: /^写入云盘（[1-9]/ })).toBeEnabled();
  });

  test(`sct_9_four_segments_and_layout_${width}`, async ({ page }) => {
    await start(page, "waiting", width);
    await openScrape(page);
    const control = page.locator(".mp-transfer-scope");
    const lefts: number[] = [];
    for (const name of segments) {
      const button = control.getByRole("button", { name, exact: true });
      await button.click();
      await expect(page.locator("[data-page-shell]")).toHaveCount(0);
      await expect(button).toHaveAttribute("aria-pressed", "true");
      await expect(button).toBeFocused();
      lefts.push((await control.boundingBox())!.x);
      expect(await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth)).toBeLessThanOrEqual(1);
    }
    for (const left of lefts) expect(Math.abs(left - lefts[0]!)).toBeLessThanOrEqual(1);
    await layout(page);
  });

  test(`sct_9_scrolled_rows_pass_under_the_toolbar_with_their_buttons_${width}`, async ({ page }) => {
    await start(page, "many", width);
    await openScrape(page);
    const above = await page.locator(".mp-scrape-page").evaluate(async (node) => {
      const scroller = node.closest<HTMLElement>(".mp-content-scroll")!;
      const bar = document.querySelector(".mp-toolbar")!.getBoundingClientRect();
      const seen = { under: 0, above: 0 };
      for (const top of [260, 280, 300, 320]) {
        scroller.scrollTop = top;
        await new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve)));
        for (const button of node.querySelectorAll(".mp-task-actions button")) {
          const box = button.getBoundingClientRect();
          const x = box.x + box.width / 2, y = box.y + box.height / 2;
          if (y < bar.top || y > bar.bottom) continue;
          seen.under += 1;
          if (button.contains(document.elementFromPoint(x, y))) seen.above += 1;
        }
      }
      return seen;
    });
    expect(above.under).toBeGreaterThan(0);
    expect(above.above).toBe(0);
  });

  test(`sct_perf_open_${width}`, async ({ page }) => {
    await start(page, "many", width);
    // The app fetches the code of the page while it is idle.
    await page.waitForLoadState("networkidle");
    await page.getByRole("navigation").getByRole("button", { name: /^传输/ }).click();
    await expect(page.locator("[data-page-shell]")).toHaveCount(0);
    const elapsed = await page.evaluate(async () => {
      const button = [...document.querySelectorAll<HTMLButtonElement>(".mp-transfer-scope button")].find((item) => item.textContent?.trim() === "刮削")!;
      const start = performance.now();
      button.click();
      await new Promise<void>((resolve) => {
        const check = () => document.querySelector('.mp-scrape-page [role="option"]') ? resolve() : requestAnimationFrame(check);
        check();
      });
      return performance.now() - start;
    });
    expect(elapsed).toBeLessThanOrEqual(300);
    await expect(page.getByRole("button", { name: /全部 2,879/ })).toBeVisible();
  });

  test(`sct_6_ball_navigation_dialog_and_count_${width}`, async ({ page }) => {
    await start(page, "running", width);
    const ball = page.locator(".mp-bubble-ball");
    await expect(ball.locator(".mp-bubble-badge")).toBeVisible();
    const sidebar = page.getByRole("navigation").getByRole("button", { name: /传输/ });
    // Both numbers grow while the queues load.
    await expect.poll(async () => (await sidebar.innerText()).replace(/\D/g, "") === (await ball.locator(".mp-bubble-badge").innerText()).trim()).toBe(true);
    await ball.hover();
    const panel = page.getByRole("region", { name: "传输摘要" });
    await panel.getByRole("tab", { name: "刮削", exact: true }).click();
    await panel.getByRole("button", { name: "完整传输" }).click();
    await expect(page.locator("[data-page-shell]")).toHaveCount(0);
    await expect(page.locator(".mp-transfer-scope").getByRole("button", { name: "刮削", exact: true })).toHaveAttribute("aria-pressed", "true");
    await expect(page.getByRole("button", { name: "不写入" }).first()).toBeVisible();
    await ball.hover();
    await panel.getByRole("tab", { name: "刮削", exact: true }).click();
    await panel.getByRole("button", { name: "停止", exact: true }).click();
    const dialog = page.getByRole("dialog", { name: "停止查找？" });
    await expect(dialog).toBeVisible();
    await page.keyboard.press("Enter");
    await expect(dialog).toHaveCount(0);
  });
}
