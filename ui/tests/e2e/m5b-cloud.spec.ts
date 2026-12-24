import path from "node:path";
import { expect, test, type Page } from "@playwright/test";

const SHOTS = path.resolve(import.meta.dirname, "../../dist/playwright/lc15");

async function signIn(page: Page) {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("/?scenario=m5b&chrome=hidden&delayMs=0");
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
}

function createDialog(page: Page) {
  return page.getByRole("dialog", { name: "粘贴链接或打开种子" });
}

async function openTasksFromBubble(page: Page) {
  await page.getByRole("button", { name: /云下载，\d+ 个活动任务/ }).hover();
  const panel = page.getByRole("region", { name: "传输摘要" });
  await expect(panel).toBeVisible();
  await panel.getByRole("button", { name: "完整传输", exact: true }).click();
  await expect(page.getByRole("heading", { name: "云任务", exact: true })).toBeVisible();
}

test("precheck, target selection, zero-write cancel and per-line admission", async ({ page }) => {
  await signIn(page);
  await page.getByRole("button", { name: "云下载", exact: true }).click();
  let dialog = createDialog(page);
  await expect(dialog).toBeVisible();
  await dialog.getByRole("textbox").fill([
    "https://example.com/a.bin",
    "magnet:?xt=urn:btih:abc",
    "https://example.com/a.bin",
    "not a link",
  ].join("\n"));
  await expect(dialog.getByText("已识别 2 个链接 · 重复 1 行 · 无效 1 行", { exact: true })).toBeVisible();
  const rows = dialog.getByRole("list", { name: "下载链接" });
  await expect(rows.getByRole("listitem")).toHaveCount(4);
  await expect(rows.getByText("重复链接", { exact: false })).toBeVisible();
  await expect(rows.getByText("格式不支持", { exact: false })).toBeVisible();
  await dialog.getByRole("button", { name: "取消", exact: true }).click();
  await expect(dialog).toHaveCount(0);

  await openTasksFromBubble(page);
  await expect(page.getByRole("button", { name: "进行中", exact: true })).toHaveAttribute("aria-pressed", "true");
  await page.getByRole("button", { name: "加载更多", exact: true }).click();
  await expect(page.getByText("已加载 4 项", { exact: true })).toBeVisible();
  await page.getByRole("navigation").getByRole("button", { name: "全部文件", exact: true }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();

  await page.getByRole("button", { name: "云下载", exact: true }).click();
  dialog = createDialog(page);
  await dialog.getByRole("textbox").fill("https://example.com/a.bin\nmagnet:?xt=urn:btih:abc");
  await expect(dialog.getByText("已识别 2 个链接", { exact: true })).toBeVisible();
  await dialog.getByRole("button", { name: "更改", exact: true }).click();
  const picker = page.getByRole("dialog", { name: "选择云下载位置" });
  await picker.getByRole("option", { name: "旅行照片", exact: true }).click();
  await picker.getByRole("button", { name: "下载到此处", exact: true }).click();
  await expect(dialog.getByText("云盘 / 旅行照片", { exact: true })).toBeVisible();
  await dialog.getByRole("button", { name: "添加 2 个任务", exact: true }).click();
  const results = dialog.getByRole("region", { name: "提交结果" });
  await expect(results.getByRole("listitem")).toHaveCount(2);
  await expect(results.getByText("已创建", { exact: true })).toHaveCount(2);
  await expect(dialog.getByText("部分行结果未知，只能按原提交核对；不会自动重新提交。")).toHaveCount(0);
  await dialog.getByRole("button", { name: "查看云任务", exact: true }).click();
  await expect(page.getByRole("heading", { name: "云任务", exact: true })).toBeVisible();
  await expect(page.getByRole("button", { name: "新建云下载", exact: true })).toBeVisible();
});

test("lost receipts reconcile by original submission and stay pending in the task list", async ({ page }) => {
  await signIn(page);
  await page.getByRole("button", { name: "云下载", exact: true }).click();
  const dialog = createDialog(page);
  await dialog.getByRole("textbox").fill("https://example.com/lost.bin\nhttps://example.com/reject.bin");
  await expect(dialog.getByText("已识别 2 个链接", { exact: true })).toBeVisible();
  await dialog.getByRole("button", { name: "添加 2 个任务", exact: true }).click();
  const results = dialog.getByRole("region", { name: "提交结果" });
  await expect(results.getByText(/待核对/)).toBeVisible();
  await expect(results.getByText("失败 · 提交内容不符合云下载要求。", { exact: true })).toBeVisible();
  await expect(results.getByText("部分行结果未知，只能按原提交核对；不会自动重新提交。")).toBeVisible();
  await expect(dialog.getByRole("button", { name: /重新提交|重试/ })).toHaveCount(0);
  await expect(results.getByRole("button", { name: "核对状态", exact: true })).toHaveCount(1);
  await results.getByRole("button", { name: "核对状态", exact: true }).click();
  await expect(dialog.getByText("已核对，任务已创建。", { exact: true })).toBeVisible();
  await expect(results.getByText("已创建", { exact: true })).toBeVisible();
  await expect(results.getByText("部分行结果未知，只能按原提交核对；不会自动重新提交。")).toHaveCount(0);
  await dialog.getByRole("button", { name: "查看云任务", exact: true }).click();
  await expect(page.getByRole("heading", { name: "云任务", exact: true })).toBeVisible();
  await expect(page.getByRole("region", { name: "待确认提交" })).toHaveCount(0);

  await page.getByRole("button", { name: "新建云下载", exact: true }).click();
  const second = createDialog(page);
  await second.getByRole("textbox").fill("https://example.com/lost2.bin");
  await expect(second.getByText("已识别 1 个链接", { exact: true })).toBeVisible();
  await second.getByRole("button", { name: "添加 1 个任务", exact: true }).click();
  await expect(second.getByRole("region", { name: "提交结果" }).getByText(/待核对/)).toBeVisible();
  await second.getByRole("button", { name: "完成", exact: true }).click();
  await expect(second).toHaveCount(0);
  const pending = page.getByRole("region", { name: "待确认提交" });
  await expect(pending).toBeVisible();
  await expect(pending.getByText("第 1 行", { exact: true })).toBeVisible();
  await pending.getByRole("button", { name: "核对状态", exact: true }).click();
  await expect(page.getByText("已核对，任务已创建。", { exact: true })).toBeVisible();
  await expect(pending).toHaveCount(0);
});

test("paging, failed resubmit and local-only record removal", async ({ page }) => {
  await signIn(page);
  await openTasksFromBubble(page);
  await expect(page.getByRole("button", { name: "进行中", exact: true })).toHaveAttribute("aria-pressed", "true");
  await page.getByRole("button", { name: "加载更多", exact: true }).click();
  await expect(page.getByText("已加载 4 项", { exact: true })).toBeVisible();
  await expect(page.getByRole("button", { name: "停止观察", exact: true })).toHaveCount(0);

  await page.getByRole("button", { name: "失败", exact: true }).click();
  const failedRow = page.getByRole("listitem").filter({ hasText: "失效链接.bin" });
  await expect(failedRow).toBeVisible();
  await failedRow.getByRole("button", { name: "重新提交", exact: true }).click();
  const dialog = createDialog(page);
  await expect(dialog).toBeVisible();
  await dialog.getByRole("button", { name: "取消", exact: true }).click();
  await expect(dialog).toHaveCount(0);
  await failedRow.getByRole("button", { name: /更多操作/ }).click();
  await page.getByRole("menuitem", { name: "移除记录", exact: true }).click();
  const remove = page.getByRole("dialog", { name: "移除云任务记录？" });
  await expect(remove.getByText("仅移除本地任务记录，不会删除云端文件，也不会停止云端下载。")).toBeVisible();
  await remove.getByRole("button", { name: "保留记录", exact: true }).click();
  await expect(remove).toHaveCount(0);
  await expect(failedRow).toBeVisible();
  await failedRow.getByRole("button", { name: /更多操作/ }).click();
  await page.getByRole("menuitem", { name: "移除记录", exact: true }).click();
  await remove.getByRole("button", { name: "移除记录", exact: true }).click();
  await expect(page.getByText("已移除任务记录。", { exact: true })).toBeVisible();
  await expect(page.getByRole("listitem").filter({ hasText: "失效链接.bin" })).toHaveCount(0);
  await expect(page.getByText("暂无失败的云任务", { exact: true })).toBeVisible();
});

for (const viewport of [{ width: 1440, height: 900 }, { width: 980, height: 720 }]) {
  test(`LC-11 the form says each fact once and shows no task id at ${viewport.width}`, async ({ page }) => {
    await signIn(page);
    await page.getByRole("button", { name: "云下载", exact: true }).click();
    await page.setViewportSize(viewport);
    const dialog = createDialog(page);
    await dialog.getByRole("textbox").fill("magnet:?xt=urn:btih:abc");
    await dialog.getByRole("button", { name: "打开种子文件", exact: true }).click();
    await expect(dialog.getByText("已识别 2 个链接", { exact: true })).toBeVisible();
    const rows = dialog.getByRole("list", { name: "下载链接" }).getByRole("listitem");
    await expect(rows.nth(0)).toHaveText("magnet:?xt=urn:btih:abc磁力链接");
    await expect(rows.nth(1)).toHaveText("示例种子.torrent种子文件");
    await page.screenshot({ path: path.join(SHOTS, `cloud-rows-${viewport.width}.png`), animations: "disabled" });
    await dialog.getByRole("button", { name: "添加 2 个任务", exact: true }).click();
    const results = dialog.getByRole("region", { name: "提交结果" });
    await expect(results.getByText("已创建", { exact: true })).toHaveCount(2);
    await expect(results).not.toContainText("preview-cloud-");
    await results.scrollIntoViewIfNeeded();
    await page.screenshot({ path: path.join(SHOTS, `cloud-result-${viewport.width}.png`), animations: "disabled" });
  });
}
