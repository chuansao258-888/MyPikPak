// Live-check round 016, lane B: extracting beside the archive, the sign of a running pack, the plate of
// the path, the finished tasks of the ball and the share with one single item.
import { expect, test, type Page } from "@playwright/test";
import { shoot, signInAt } from "./helpers/lc15-pages";

/** The accessible name of a row holds its size and date too, so the title of the name decides. */
const row = (page: Page, name: string) =>
  page.getByRole("option").filter({ has: page.getByTitle(name, { exact: true }) });

async function addCloudTask(page: Page, fill: (dialog: ReturnType<Page["getByRole"]>) => Promise<void>) {
  await page.getByRole("button", { name: "云下载", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "粘贴链接或打开种子" });
  await fill(dialog);
  await page.clock.runFor(600);
  await dialog.getByRole("button", { name: "添加 1 个任务", exact: true }).click();
  await page.clock.runFor(300);
  // UX-01: the dialog closes with the press and the result is a notice.
  await expect(dialog).toHaveCount(0);
  await expect(page.locator(".mp-toast")).toContainText("已加入云下载");
}

for (const width of [1440, 980] as const) {
  test(`LC-58 an archive in a folder is extracted beside itself without a question, at ${width}`, async ({ page }) => {
    await signInAt(page, width, "m5b");
    await row(page, "配乐参考.zip").click({ button: "right" });
    await page.getByRole("menuitem", { name: "移动到", exact: true }).click();
    const picker = page.getByRole("dialog", { name: "移动到" });
    await picker.getByRole("option", { name: "旅行照片", exact: true }).click();
    await picker.getByRole("button", { name: "移动到此处" }).click();
    await picker.getByRole("button", { name: "移动到", exact: true }).click();
    await expect(row(page, "配乐参考.zip")).toHaveCount(0);
    await row(page, "旅行照片").dblclick();
    await row(page, "配乐参考.zip").dblclick();

    await page.getByRole("button", { name: "解压", exact: true }).click();
    const confirm = page.getByRole("region", { name: "在线解压" });
    await expect(confirm.getByText("将解压到「旅行照片」。", { exact: true })).toBeVisible();
    await expect(page.getByRole("dialog")).toHaveCount(0);
    await shoot(page, `lc16-b-extract-target-${width}.png`);

    await confirm.getByRole("button", { name: "更改", exact: true }).click();
    const change = page.getByRole("dialog", { name: "选择解压位置" });
    await expect(change).toBeVisible();
    await change.getByRole("button", { name: "取消", exact: true }).click();
    await expect(confirm.getByText("将解压到「旅行照片」。", { exact: true })).toBeVisible();

    await confirm.getByRole("button", { name: "确认解压", exact: true }).click();
    const panel = page.getByRole("region", { name: "解压进度" });
    await expect(panel.getByText("解压完成", { exact: true })).toBeVisible({ timeout: 10_000 });
    await expect(panel.getByText("已解压到「旅行照片」。", { exact: true })).toBeVisible();
    await expect(panel.getByRole("button", { name: "打开文件夹", exact: true })).toHaveCount(1);
    await shoot(page, `lc16-b-extract-done-${width}.png`);
    await panel.getByRole("button", { name: "打开文件夹", exact: true }).click();
    await expect(page.getByRole("heading", { name: "旅行照片", exact: true })).toBeVisible();
  });

  test(`A11 LC-61 the row says that it is packed or unpacked until the answer, at ${width}`, async ({ page }) => {
    await signInAt(page, width, "m5c-tar", "&tarName=server&tarDelayMs=2500");
    await row(page, "旅行照片").click();
    await page.getByRole("button", { name: "打包为 tar" }).click();
    await page.getByRole("dialog", { name: "打包为 tar" }).getByRole("button", { name: "打包" }).click();
    await expect(row(page, "旅行照片").getByText("打包中…")).toBeVisible();
    await shoot(page, `lc16-b-pack-running-${width}.png`);

    await expect(row(page, "旅行照片.tar")).toBeVisible();
    await expect(page.getByText("打包中…")).toHaveCount(0);
    await row(page, "旅行照片.tar").click();
    await page.getByRole("button", { name: "解包为文件夹" }).click();
    await expect(row(page, "旅行照片").getByText("解包中…")).toBeVisible();
    await shoot(page, `lc16-b-unpack-running-${width}.png`);
    await expect(row(page, "旅行照片")).toBeVisible();
    await expect(page.getByText("解包中…")).toHaveCount(0);
  });

  test(`UI-61 the plate behind the path ends with the path, at ${width}`, async ({ page }) => {
    await signInAt(page, width, "long-title");
    await page.getByRole("option", { name: /2026 夏季归档/ }).dblclick();
    const bar = page.locator(".mp-breadcrumb-row:visible");
    const plate = bar.locator(".mp-crumb-path");
    await expect(plate.locator(".mp-crumb-item")).toHaveCount(2);
    const [barBox, plateBox, lastBox] = await Promise.all([
      bar.boundingBox(), plate.boundingBox(), plate.locator(".mp-crumb-item").last().boundingBox()]);
    expect(plateBox!.width).toBeLessThan(barBox!.width / 2);
    // Only the padding of the plate stands behind the last name.
    expect(plateBox!.x + plateBox!.width - (lastBox!.x + lastBox!.width)).toBeLessThanOrEqual(16);
    await shoot(page, `lc16-b-path-plate-${width}.png`);
  });

  test(`B1 UI-64 the tab 完成 shows the finished cloud tasks, newest first, at ${width}`, async ({ page }) => {
    await signInAt(page, width, "m5b");
    // React shows a part that loads late by a timer, so the dialog is loaded before the clock stops.
    await page.getByRole("button", { name: "云下载", exact: true }).click();
    const loaded = page.getByRole("dialog", { name: "粘贴链接或打开种子" });
    await loaded.getByRole("button", { name: "取消", exact: true }).click();
    await expect(loaded).toHaveCount(0);
    const firstFinish = new Date("2026-11-22T20:05:00+08:00");
    await page.clock.setFixedTime(firstFinish);
    await page.clock.pauseAt(firstFinish);
    const ball = page.getByRole("button", { name: /^云下载，\d+ 个活动任务$/ });
    const others = Number(/\d+/.exec((await ball.getAttribute("aria-label")) ?? "")?.[0]);
    await addCloudTask(page, (dialog) => dialog.getByRole("button", { name: "打开种子文件", exact: true }).click());
    await expect(ball).toHaveAccessibleName(`云下载，${others + 1} 个活动任务`);
    // Finish the seed first, then move the clock back so insertion order disagrees with finish time.
    await page.clock.runFor(1_200);
    await expect(ball).toHaveAccessibleName(`云下载，${others} 个活动任务`);
    await page.clock.setFixedTime(new Date("2026-11-22T20:00:00+08:00"));
    await addCloudTask(page, (dialog) => dialog.getByRole("textbox").fill("https://example.com/a.bin"));
    await expect(ball).toHaveAccessibleName(`云下载，${others + 1} 个活动任务`);

    await page.clock.runFor(1_200);
    await page.clock.resume();
    await ball.hover();
    const panel = page.getByRole("region", { name: "传输摘要" });
    await panel.getByRole("tab", { name: "完成", exact: true }).click();
    const rows = panel.locator(".mp-bubble-recent-row");
    await expect(rows).toHaveCount(2);
    await expect(rows.nth(0)).toContainText("示例种子内容.mkv");
    await expect(rows.nth(1)).toContainText("云下载任务 1");
    await expect(rows.locator(".mp-bubble-source")).toHaveText(["云端", "云端"]);
    await expect(panel.getByText("共 2 项任务", { exact: true })).toBeVisible();
    await shoot(page, `lc16-b-bubble-finished-${width}.png`);
  });

  test(`UI-66 a share with one single item is ready to save, and its notice keeps a gap, at ${width}`, async ({ page }) => {
    await page.setViewportSize({ width, height: width === 980 ? 720 : 900 });
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/?scenario=share-external&chrome=hidden&shareMode=single-own", { timeout: 15_000 });
    // LC-116 R4: without a selection the whole level is saved, so one item needs no click.
    await expect(page.getByRole("option")).toHaveCount(1);
    await expect(page.getByRole("option", { name: /行程计划/ })).toBeVisible();
    await expect(page.getByRole("button", { name: "保存到网盘" })).toBeEnabled();
    await shoot(page, `lc16-b-share-single-${width}.png`);

    await page.getByRole("button", { name: "保存到网盘" }).click();
    const picker = page.getByRole("dialog", { name: "保存到网盘" });
    await picker.getByRole("option", { name: /旅行照片/ }).click();
    await picker.getByRole("button", { name: "保存到此处" }).click();
    await expect(page.getByText("这是你自己的分享，文件已在你的云盘中。", { exact: true })).toBeVisible();
    const [list, notice] = await Promise.all([
      page.locator(".mp-external-body").boundingBox(), page.locator(".mp-external-share .mp-inline-notice").boundingBox()]);
    expect(notice!.y - (list!.y + list!.height)).toBeCloseTo(12, 0);
    await shoot(page, `lc16-b-share-notice-${width}.png`);
  });
}
