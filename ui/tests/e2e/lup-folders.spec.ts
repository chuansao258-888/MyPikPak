import { expect, test, type Page } from "@playwright/test";

type LupState = "confirm" | "running" | "slowed" | "offline" | "full" | "failures" | "done" | "scale";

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
    await expect(page.getByRole("option", { name: /示例套图 009/ })).toBeVisible();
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
    await resume.click();
    await expect(summary.getByText(/云盘空间不足/)).toHaveCount(0);
  });

  test(`lup_b30 failures panel at ${width}px: heading without folder name and single retry control`, async ({ page }) => {
    await openLupState(page, "failures", width);
    const row = page.getByRole("option", { name: /示例套图 011/ });
    await expect(row.getByRole("button", { name: "重试", exact: true })).toBeVisible();
    await row.getByRole("button", { name: "查看失败文件 示例套图 011" }).click();
    const panel = page.getByRole("region", { name: "示例套图 011 失败文件列表" });
    await expect(panel).toBeVisible();
    await expect(panel.getByText("3 个文件没有上传", { exact: true })).toBeVisible();
    await expect(panel.getByRole("button", { name: "重试这 3 个" })).toBeVisible();
    await expect(row.getByRole("button", { name: "重试", exact: true })).toHaveCount(0);
    await expect(panel.getByText("img_0123.jpg")).toBeVisible();
    await expect(panel.getByText("文件已被移走")).toBeVisible();
  });

  test(`lup_b31 done state at ${width}px: completion summary and clear button`, async ({ page }) => {
    await openLupState(page, "done", width);
    const summary = page.getByRole("region", { name: "上传总览" });
    await expect(summary.getByText("已完成 · 300 个文件夹 · 239,997 个文件 · 3 个没有上传")).toBeVisible();
    await expect(summary.getByRole("button", { name: "清除已完成", exact: true })).toBeVisible();
    await expect(page.getByRole("option", { name: /示例套图 300/ }).getByRole("button", { name: "打开文件夹" })).toBeVisible();
  });

  test(`lup_b33 scale virtualization at ${width}px: 2000 jobs render windowed slice`, async ({ page }) => {
    await openLupState(page, "scale", width);
    await expect(page.getByRole("option", { name: /示例套图 0001/ })).toBeVisible();
    const rendered = await page.getByRole("option").count();
    expect(rendered).toBeGreaterThan(0);
    expect(rendered).toBeLessThan(80);
  });
}
