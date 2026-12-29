import { expect, test, type Page } from "@playwright/test";

type LupState = "confirm" | "running" | "slowed" | "offline" | "full" | "failures" | "done" | "scale" | "scale-failures";

async function openLupState(page: Page, lupState: LupState, width: number) {
  await page.setViewportSize({ width, height: width < 1000 ? 720 : 900 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto(`/?scenario=m7b&lupState=${lupState}&chrome=hidden&delayMs=0`);
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
  if (lupState === "confirm") return;
  await page.getByRole("navigation", { name: "主导航" }).getByRole("button", { name: /传输/ }).click();
  await expect(page.getByRole("heading", { name: "传输", exact: true })).toBeVisible();
  await page.getByRole("button", { name: "本地上传", exact: true }).click();
}

for (const width of [1440, 980]) {
  test(`lup_b10_b26 confirm dialog at ${width}px: large drop, space warning, Enter confirms`, async ({ page }) => {
    await openLupState(page, "confirm", width);
    await page.getByRole("button", { name: "上传", exact: true }).click();
    await page.getByRole("menuitem", { name: "上传文件夹", exact: true }).click();
    const dialog = page.getByRole("dialog", { name: "确认上传" });
    await expect(dialog).toBeVisible();
    await expect(dialog.getByText(/300 个文件夹/)).toBeVisible();
    await expect(dialog.getByText(/云盘剩余 98\.20 GB/)).toBeVisible();
    await expect(dialog.getByText(/其余 292 个文件夹/)).toBeVisible();
    const start = dialog.getByRole("button", { name: "开始上传", exact: true });
    await expect(start).toBeEnabled();
    await page.keyboard.press("Enter");
    await expect(dialog).toHaveCount(0);
  });

  test(`lup_b30_b31 running state at ${width}px: summary, chips, rows and pause all`, async ({ page }) => {
    await openLupState(page, "running", width);
    const summary = page.getByRole("region", { name: "上传总览" });
    await expect(summary).toBeVisible();
    await expect(summary.getByText("第 12 / 300 个文件夹 · 9,640 / 240,000 个文件")).toBeVisible();
    await expect(summary.getByText("6.2 MB/s · 约剩 6 小时 20 分")).toBeVisible();
    await expect(summary.getByRole("button", { name: "全部暂停" })).toBeVisible();
    for (const chip of ["全部", "未完成", "已完成", "失败"]) {
      await expect(page.getByRole("button", { name: chip, exact: true })).toBeVisible();
    }
    await expect(page.getByRole("option", { name: /示例套图 011/ })).toBeVisible();
    await expect(page.getByRole("option", { name: /示例套图 012/ })).toContainText("356 / 790");
    await expect(page.getByRole("option", { name: /示例套图 013/ })).toContainText("等待中");
  });

  test(`lup_b32 slowed gate at ${width}px: quiet banner, countdown and pause all visible`, async ({ page }) => {
    await openLupState(page, "slowed", width);
    const summary = page.getByRole("region", { name: "上传总览" });
    await expect(summary.getByText(/服务器要求放慢速度，\d+:\d{2} 后自动继续/)).toBeVisible();
    await expect(summary.getByRole("button", { name: "全部暂停" })).toBeVisible();
    await expect(page.getByRole("option", { name: /示例套图 012/ })).toContainText("已暂停片刻");
  });

  test(`lup_b32 offline gate at ${width}px: warning banner and pause all visible`, async ({ page }) => {
    await openLupState(page, "offline", width);
    const summary = page.getByRole("region", { name: "上传总览" });
    await expect(summary.getByText("网络中断，恢复后自动继续")).toBeVisible();
    await expect(summary.getByRole("button", { name: "全部暂停" })).toBeVisible();
    await expect(page.getByRole("option", { name: /示例套图 012/ })).toContainText("等待网络");
  });

  test(`lup_b32 full gate at ${width}px: space banner with resume button`, async ({ page }) => {
    await openLupState(page, "full", width);
    const summary = page.getByRole("region", { name: "上传总览" });
    await expect(summary.getByText(/云盘空间不足，已停下/)).toBeVisible();
    await expect(page.getByRole("option", { name: /示例套图 236/ })).toContainText("已停下");
    const resume = summary.getByRole("button", { name: "继续", exact: true });
    await expect(resume).toBeVisible();
    await page.screenshot({ path: test.info().outputPath("stopped-full.png") });
    await resume.click();
    await expect(summary.getByText(/云盘空间不足/)).toHaveCount(0);
  });

  test(`lup_b30 failures page at ${width}px: opens at failed, no duplicate folder name, single retry control`, async ({ page }) => {
    await openLupState(page, "failures", width);
    const row = page.getByRole("option", { name: /示例套图 011/ });
    await expect(row.getByRole("button", { name: "重试", exact: true })).toBeVisible();
    await row.getByRole("button", { name: "查看文件 示例套图 011" }).click();
    await expect(page.getByRole("heading", { name: "示例套图 011", exact: true })).toBeVisible();
    const summary = page.getByRole("region", { name: "文件夹上传总览" });
    await expect(summary).toBeVisible();
    await expect(summary.getByText("示例套图 011")).toHaveCount(0);
    await expect(page.getByRole("button", { name: /失败\s*3/ })).toHaveAttribute("aria-pressed", "true");
    await expect(page.getByRole("button", { name: "重试", exact: true })).toHaveCount(1);
    const fileList = page.getByRole("list", { name: /示例套图 011/ });
    await expect(fileList.getByText("img_0123.jpg")).toBeVisible();
    await expect(fileList.getByText("校验时未在云端找到")).toBeVisible();
  });

  test(`lup_b31 done state at ${width}px: completion summary and clear button`, async ({ page }) => {
    await openLupState(page, "done", width);
    const summary = page.getByRole("region", { name: "上传总览" });
    await expect(summary.getByText("已完成 · 300 个文件夹 · 239,997 个文件 · 3 个没有上传")).toBeVisible();
    await expect(summary.getByRole("button", { name: "清除已完成", exact: true })).toBeVisible();
    await expect(page.getByRole("option", { name: /示例套图 300/ }).getByRole("button", { name: "打开文件夹" })).toBeVisible();
  });

  test(`lup_b33_b35 scale virtualization and order at ${width}px: 2000 jobs render windowed slice with running first`, async ({ page }) => {
    await openLupState(page, "scale", width);
    // LUP-B35: running job (0101) leads 「全部」, followed by waiting (0102); done rows sit at the end.
    const firstOption = page.getByRole("option").first();
    await expect(firstOption).toContainText("示例套图 0101");
    await expect(page.getByRole("option").nth(1)).toContainText("示例套图 0102");
    const rendered = await page.getByRole("option").count();
    expect(rendered).toBeGreaterThan(0);
    expect(rendered).toBeLessThan(80);
  });

  for (const state of ["scale", "failures"] as const) {
    test(`the last row of ${state} scrolls clear of the floating ball at ${width}px`, async ({ page }) => {
      await openLupState(page, state, width);
      const scroller = page.locator(".mp-content-scroll");
      // Twice: the virtual list measures its end on the first jump.
      for (let jump = 0; jump < 2; jump += 1) {
        await scroller.evaluate((el) => { el.scrollTop = el.scrollHeight; el.dispatchEvent(new Event("scroll")); });
        await page.waitForTimeout(150);
      }
      const row = await page.getByRole("option").last().boundingBox();
      const ball = await page.getByRole("button", { name: /个活动任务$/ }).boundingBox();
      expect(row!.y + row!.height).toBeLessThanOrEqual(ball!.y);
    });
  }

  test(`lup_f2_b30 300 jobs opening failed files page from middle at ${width}px: reaches last failed file and returns`, async ({ page }) => {
    await openLupState(page, "scale-failures", width);
    await expect(page.getByRole("option").first()).toContainText("示例套图 0001");

    const scroller = page.locator(".mp-content-scroll");

    // Scroll to the failed job in the middle (index 150 -> 示例套图 0151) and open its 105-item files page.
    await scroller.evaluate((el) => {
      el.scrollTop = 150 * 56;
      el.dispatchEvent(new Event("scroll"));
    });
    const midRow = page.getByRole("option", { name: /示例套图 0151/ });
    await expect(midRow).toBeVisible();
    const midRowBefore = await midRow.boundingBox();
    expect(midRowBefore).not.toBeNull();
    await midRow.getByRole("button", { name: "查看文件 示例套图 0151" }).click();

    await expect(page.getByRole("heading", { name: "示例套图 0151", exact: true })).toBeVisible();
    await expect(page.getByRole("button", { name: /失败\s*105/ })).toHaveAttribute("aria-pressed", "true");
    await expect(page.getByRole("button", { name: "重试", exact: true })).toHaveCount(1);

    // 1. List is not inside a listbox, and its first row starts below the summary card.
    const fileList = page.getByRole("list", { name: /示例套图 0151/ });
    await expect(fileList).toBeVisible();
    await expect(fileList.getByText("img_0001.jpg")).toBeVisible();
    expect(await fileList.locator("xpath=ancestor::*[@role='listbox']").count()).toBe(0);
    const summaryBox = await page.getByRole("region", { name: "文件夹上传总览" }).boundingBox();
    const firstRowBox = await fileList.getByRole("listitem").first().boundingBox();
    expect(summaryBox).not.toBeNull();
    expect(firstRowBox).not.toBeNull();
    expect(firstRowBox!.y).toBeGreaterThanOrEqual(summaryBox!.y + summaryBox!.height);

    const assertRowsOrderedAndDisjoint = async () => {
      const rows = fileList.locator('[role="listitem"]:not([aria-hidden="true"])');
      await expect.poll(() => rows.count()).toBeGreaterThan(2);
      const boxes = await rows.evaluateAll((els) =>
        els.map((el) => {
          const rect = el.getBoundingClientRect();
          return { y: rect.y, height: rect.height };
        }),
      );
      expect(boxes.length).toBeGreaterThan(2);
      for (let i = 0; i < boxes.length - 1; i += 1) {
        expect(boxes[i]!.y + boxes[i]!.height).toBeLessThanOrEqual(boxes[i + 1]!.y + 1);
      }
    };

    // 2. List height stays the same (within 4 px) at the top, in the middle, and at the end.
    const topHeight = (await fileList.boundingBox())!.height;

    await scroller.evaluate((el) => {
      el.scrollTop = Math.floor(el.scrollHeight / 2);
      el.dispatchEvent(new Event("scroll"));
    });
    await page.waitForTimeout(150);
    const midHeight = (await fileList.boundingBox())!.height;
    expect(Math.abs(midHeight - topHeight)).toBeLessThanOrEqual(4);
    await assertRowsOrderedAndDisjoint();

    // Scroll to the end to confirm all 105 failed files are reachable.
    for (let jump = 0; jump < 2; jump += 1) {
      await scroller.evaluate((el) => { el.scrollTop = el.scrollHeight; el.dispatchEvent(new Event("scroll")); });
      await page.waitForTimeout(150);
    }
    await expect(fileList.getByText("img_0105.jpg")).toBeVisible();
    const endHeight = (await fileList.boundingBox())!.height;
    expect(Math.abs(endHeight - topHeight)).toBeLessThanOrEqual(4);
    await assertRowsOrderedAndDisjoint();

    // 4. Back returns to the folder list at folder 0151's old place (within 4 px); End/Home jump to 0300/0001.
    await page.getByRole("button", { name: "返回", exact: true }).click();
    await expect(page.getByRole("region", { name: "上传总览" })).toBeVisible();
    const midRowAfter = page.getByRole("option", { name: /示例套图 0151/ });
    await expect(midRowAfter).toBeVisible();
    const midRowAfterBox = await midRowAfter.boundingBox();
    expect(midRowAfterBox).not.toBeNull();
    expect(Math.abs(midRowAfterBox!.y - midRowBefore!.y)).toBeLessThanOrEqual(4);

    await midRowAfter.focus();
    await page.keyboard.press("End");
    await expect(page.getByRole("option", { name: /示例套图 0300/ })).toBeVisible();
    await page.keyboard.press("Home");
    await expect(page.getByRole("option", { name: /示例套图 0001/ })).toBeVisible();
  });
}
