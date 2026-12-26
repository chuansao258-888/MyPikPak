import { expect, test, type Page } from "@playwright/test";
import { openLibraryImport } from "./helpers/library";

async function importSeeds(page: Page, width: number) {
  await openLibraryImport(page, width);
  const dialog = page.getByRole("dialog", { name: "导入到影库" });
  for (const name of ["A", "B"]) await dialog.getByRole("button", { name: `选择 影库示例 ${name}` }).click();
  await dialog.getByRole("button", { name: "导入", exact: true }).click();
  await expect(page.locator(".mp-work-poster-card").first()).toBeVisible();
}

async function shot(page: Page, state: string) {
  await page.screenshot({ path: test.info().outputPath(`${state}.png`) });
}

async function openOrganize(page: Page, width: number, params: string) {
  await page.setViewportSize({ width, height: width === 980 ? 720 : 900 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto(`/?scenario=library&chrome=hidden&delayMs=0&${params}`, { timeout: 15_000 });
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await page.getByRole("button", { name: "影库", exact: true }).click();
  await importSeeds(page, width);
  await page.getByRole("button", { name: "管理影库文件夹", exact: true }).click();
  await page.getByRole("menuitem", { name: "整理文件夹…", exact: true }).click();
  const picker = page.getByRole("dialog", { name: "选择要整理的文件夹" });
  for (const name of ["A", "B"]) await picker.getByRole("button", { name: `选择 影库示例 ${name}` }).click();
  await picker.getByRole("button", { name: "选择 2 个文件夹", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "整理文件夹" });
  await expect(dialog).toBeVisible();
  return dialog;
}

for (const width of [1440, 980]) {
  test(`LIB-B34/B40/B46 preview, mismatch group, run in the popover, done and undo at ${width}`, async ({ page }) => {
    const runtimeErrors: string[] = [];
    page.on("pageerror", (error) => runtimeErrors.push(error.message));
    const dialog = await openOrganize(page, width, "organizeStepDelayMs=250");

    // LIB-B34: the button names the number of folders it moves; nothing ran yet.
    await expect(dialog.getByRole("button", { name: "会整理 13", exact: true })).toBeVisible();
    await expect(dialog.getByRole("button", { name: "不处理 7", exact: true })).toBeVisible();
    await expect(dialog.getByRole("button", { name: "开始整理 13 个文件夹", exact: true })).toBeEnabled();
    await expect(dialog.getByText("只移动，不删除；完成后可以撤销")).toBeVisible();

    await shot(page, "preview");

    // LIB-B42: the mismatch group stands unticked with both names, like the left out rows.
    await dialog.getByRole("button", { name: "不处理 7", exact: true }).click();
    await expect(dialog.getByRole("heading", { name: "番号相同，名称不同" })).toBeVisible();
    await expect(dialog.getByRole("heading", { name: "不处理的文件夹" })).toBeVisible();
    const mismatchRow = dialog.locator('[data-row-id="demo|DEMO-911"]');
    await expect(mismatchRow).toContainText("DEMO-911.另一个标题.另一个女優");
    await expect(mismatchRow).toContainText("完全不同的标题");
    await expect(mismatchRow.getByRole("checkbox")).not.toBeChecked();
    await shot(page, "not-handled");
    await mismatchRow.getByRole("checkbox").click();
    await expect(dialog.getByRole("button", { name: "开始整理 14 个文件夹", exact: true })).toBeEnabled();
    await mismatchRow.getByRole("checkbox").click();

    // LIB-B34/B46: start closes the dialog; the run stands in the header popover.
    await dialog.getByRole("button", { name: "会整理 13", exact: true }).click();
    await dialog.getByRole("button", { name: "开始整理 13 个文件夹", exact: true }).click();
    await expect(dialog).toHaveCount(0);
    const progressButton = page.getByRole("button", { name: "正在整理", exact: true });
    await expect(progressButton).toBeVisible();
    await progressButton.click();
    const popover = page.getByRole("dialog", { name: "整理进度" });
    await expect(popover).toContainText(/正在整理 \d+ \/ \d+/);
    await expect(popover).toContainText("可以关闭这个面板，整理会继续");
    await expect(popover.getByRole("button", { name: "停止", exact: true })).toBeVisible();
    await shot(page, "running");
    await page.keyboard.press("Escape");

    // The run outlives the page switch.
    await page.getByRole("navigation").getByRole("button", { name: "全部文件", exact: true }).click();
    await page.getByRole("navigation").getByRole("button", { name: "影库", exact: true }).click();
    await expect(page.getByRole("button", { name: "正在整理", exact: true })).toBeVisible();

    // LIB-B40: the done result offers undo; undo is a run of its own (LIB-B46).
    const undo = page.getByRole("button", { name: "撤销", exact: true });
    await expect(undo).toBeVisible({ timeout: 20_000 });
    await expect(page.getByText(/已整理 13 个番号/)).toBeVisible();
    await shot(page, "done");
    await undo.click();
    const undoing = page.getByRole("button", { name: "正在撤销", exact: true });
    await expect(undoing).toBeVisible();
    // LIB-B46: an undo that stops stays an undo and goes on from the same place.
    await undoing.click();
    await popover.getByRole("button", { name: "停止", exact: true }).click();
    await expect(popover.getByRole("button", { name: "继续撤销", exact: true })).toBeVisible();
    await shot(page, "undo-stopped");
    await popover.getByRole("button", { name: "继续撤销", exact: true }).click();
    await page.keyboard.press("Escape");
    await expect(page.getByText(/已撤销 \d+ 个番号/)).toBeVisible({ timeout: 20_000 });
    expect(runtimeErrors).toEqual([]);
  });

  test(`LIB-B47 a partial failure lists the failed entries and offers 重试 at ${width}`, async ({ page }) => {
    const runtimeErrors: string[] = [];
    page.on("pageerror", (error) => runtimeErrors.push(error.message));
    const dialog = await openOrganize(page, width, "organizeStepDelayMs=120&organizeMode=failed");
    await dialog.getByRole("button", { name: "开始整理 13 个文件夹", exact: true }).click();
    const card = page.locator(".mp-batch-result");
    await expect(card).toBeVisible({ timeout: 20_000 });
    await expect(card).toContainText(/已整理 \d+ 个番号，\d+ 个没有完成/);
    await expect(card.getByRole("button", { name: "重试", exact: true })).toBeVisible();
    await expect(card.getByRole("button", { name: "关闭", exact: true })).toBeVisible();
    await expect(card.getByRole("button", { name: "撤销", exact: true })).toBeVisible();
    await shot(page, "done-with-failures");
    // LIB-B56: 重试 takes up the failed ones again; then nothing is left.
    await card.getByRole("button", { name: "重试", exact: true }).click();
    await expect(card).toHaveCount(0);
    await expect(page.getByText("已整理 13 个番号", { exact: true })).toBeVisible({ timeout: 20_000 });
    expect(runtimeErrors).toEqual([]);
  });

  test(`LIB-B45 the rate-limit wait names the time and 停止 works in it at ${width}`, async ({ page }) => {
    const runtimeErrors: string[] = [];
    page.on("pageerror", (error) => runtimeErrors.push(error.message));
    const dialog = await openOrganize(page, width, "organizeStepDelayMs=150&organizeMode=rate-limited");
    await dialog.getByRole("button", { name: "开始整理 13 个文件夹", exact: true }).click();
    const progressButton = page.getByRole("button", { name: "正在整理", exact: true });
    await expect(progressButton).toBeVisible();
    await progressButton.click();
    const popover = page.getByRole("dialog", { name: "整理进度" });
    await expect(popover).toContainText(/服务器要求放慢速度，\d+:\d{2} 后自动继续/, { timeout: 10_000 });
    await shot(page, "waiting");
    await popover.getByRole("button", { name: "停止", exact: true }).click();
    await expect(page.getByRole("button", { name: "整理已停止", exact: true })).toBeVisible({ timeout: 5_000 });
    await page.getByRole("button", { name: "管理影库文件夹", exact: true }).click();
    await expect(page.getByRole("menuitem", { name: "继续整理", exact: true })).toBeVisible();
    await expect(page.getByRole("menuitem", { name: "撤销上次整理", exact: true })).toBeVisible();
    expect(runtimeErrors).toEqual([]);
  });

  test(`LIB-B37 1 600 groups scroll virtualized at ${width}`, async ({ page }) => {
    const runtimeErrors: string[] = [];
    page.on("pageerror", (error) => runtimeErrors.push(error.message));
    const dialog = await openOrganize(page, width, "organizeGroups=1600");
    await expect(dialog.getByRole("button", { name: "开始整理 1,601 个文件夹", exact: true })).toBeEnabled({ timeout: 15_000 });
    const rows = dialog.locator(".mp-organize-row");
    await expect(rows.first()).toBeVisible();
    expect(await rows.count()).toBeLessThan(60);
    const list = dialog.locator(".mp-organize-list");
    await list.evaluate((node) => { node.scrollTop = node.scrollHeight / 2; });
    // The jump fills the whole list again, not only the rows that stood there before.
    await expect.poll(() => list.evaluate((node) => {
      const box = node.getBoundingClientRect();
      return [...node.querySelectorAll(".mp-organize-row")].filter((row) => {
        const { top, bottom } = row.getBoundingClientRect();
        return bottom > box.top && top < box.bottom;
      }).length;
    }), { timeout: 2_000 }).toBeGreaterThan(5);
    expect(await rows.count()).toBeLessThan(60);
    await shot(page, "scrolled");
    expect(runtimeErrors).toEqual([]);
  });

  test(`ORGUI-12 destination picker Escape restores focus to 更改 so second Escape closes dialog at ${width}`, async ({ page }) => {
    const runtimeErrors: string[] = [];
    page.on("pageerror", (error) => runtimeErrors.push(error.message));
    const dialog = await openOrganize(page, width, "organizeStepDelayMs=120");
    const changeDestination = dialog.getByRole("button", { name: "更改", exact: true }).nth(1);
    await changeDestination.click();
    const picker = page.getByRole("dialog", { name: "选择目标文件夹" });
    await expect(picker).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(picker).toHaveCount(0);
    await expect(changeDestination).toBeFocused();
    await page.keyboard.press("Escape");
    await expect(dialog).toHaveCount(0);
    expect(runtimeErrors).toEqual([]);
  });

  test(`LIB-B61 starting a new run after a stopped forward run shows replacing notice and finishes at ${width}`, async ({ page }) => {
    const runtimeErrors: string[] = [];
    page.on("pageerror", (error) => runtimeErrors.push(error.message));
    const dialog = await openOrganize(page, width, "organizeStepDelayMs=250");
    await dialog.getByRole("button", { name: "开始整理 13 个文件夹", exact: true }).click();
    const progressButton = page.getByRole("button", { name: "正在整理", exact: true });
    await expect(progressButton).toBeVisible();
    await progressButton.click();
    const popover = page.getByRole("dialog", { name: "整理进度" });
    await popover.getByRole("button", { name: "停止", exact: true }).click();
    await expect(page.getByRole("button", { name: "整理已停止", exact: true })).toBeVisible({ timeout: 5_000 });
    await shot(page, "stopped-panel");
    await page.keyboard.press("Escape");

    // Re-open via ⋯ -> 整理文件夹…: preview opens with the replacing notice instead of trapping on the stopped run.
    await page.getByRole("button", { name: "管理影库文件夹", exact: true }).click();
    await page.getByRole("menuitem", { name: "整理文件夹…", exact: true }).click();
    await expect(dialog).toBeVisible();
    await expect(dialog.getByText("上次整理还没做完，开始新的整理后不能再继续上次的")).toBeVisible();
    await shot(page, "replacing");
    await dialog.getByRole("button", { name: "开始整理 13 个文件夹", exact: true }).click();
    await expect(page.getByText("已整理 13 个番号", { exact: true })).toBeVisible({ timeout: 20_000 });
    expect(runtimeErrors).toEqual([]);
  });
}
