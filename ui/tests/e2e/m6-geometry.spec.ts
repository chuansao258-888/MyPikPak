import { expect, test, type Locator } from "@playwright/test";
import { beginShare, chooseExpiration, openM6, sharesNav } from "./m6-helpers";

async function box(target: Locator, width: number, height: number, x?: number, y?: number) {
  await expect.poll(async () => {
    const rect = await target.boundingBox();
    return rect ? Math.max(Math.abs(rect.width - width), Math.abs(rect.height - height),
      x === undefined ? 0 : Math.abs(rect.x - x), y === undefined ? 0 : Math.abs(rect.y - y)) : Infinity;
  }).toBeLessThanOrEqual(5);
}

for (const mode of ["", "clipboard-failure"]) {
  test(`create and result frame sizes ${mode || "copied"}`, async ({ page }) => {
    await openM6(page, mode);
    const create = await beginShare(page);
    // UI-33 (round 015): the shared body padding of 20 px makes the fields 36 px wider.
    // UI-41: the dialog is as high as its content instead of a fixed 419.6 px that cut the last line.
    await box(create, 560, 431.4, 440, 234);
    await box(create.locator("footer"), 558, 77, 441, 588);
    await box(create.getByRole("switch"), 44, 26, 561, 520);
    await box(create.getByLabel("有效期"), 412, 40, 561, 466);
    await chooseExpiration(page, create, "自定义日期");
    const calendar = create.getByRole("group", { name: "自定义有效期" });
    await box(calendar, 308, 304, 711, 516);
    await box(calendar.locator(".mp-date-picker-month"), 280, 44, 725, 528);
    await create.getByRole("button", { name: "2026年11月22日" }).click();
    if (!mode) await create.getByRole("switch", { name: "密码" }).click();
    await create.getByRole("button", { name: "创建分享" }).click();
    const success = page.getByRole("dialog", { name: "分享链接创建成功" });
    if (mode) await box(success, 560, 408.7, 440, 246);
    else {
      await box(success, 560, 492.7, 440, 204);
      await box(success.getByRole("button", { name: "复制链接", exact: true }), 32, 32, 947, 480);
      await box(success.getByRole("button", { name: "复制密码" }), 32, 32, 947, 536);
      await box(success.locator("footer"), 558, 77, 441, 618);
    }
  });
}

test("share table, detail and revoke geometry", async ({ page }) => {
  await openM6(page);
  await sharesNav(page).click();
  const table = page.getByRole("table");
  await expect(table.getByRole("columnheader")).toHaveText(["名称", "浏览", "转存", "关注人数", "大小", "修改时间", "分享状态", "操作"]);
  await expect.poll(async () => Math.abs((await table.getByRole("row").nth(1).boundingBox())!.height - 56)).toBeLessThanOrEqual(2);
  const row = table.getByRole("button", { name: "海边日记.mp4 1 个文件", exact: true });
  await row.dblclick(); // CONS-R2: double-click opens 分享详情
  const detail = page.getByRole("dialog", { name: "分享详情" });
  // SHR-UI-R1: 520px wide, centred on the window, fit-content height.
  await expect.poll(async () => {
    const box = await detail.boundingBox();
    return box ? Math.max(Math.abs(box.width - 520), Math.abs(box.x + box.width / 2 - 720)) : Infinity;
  }).toBeLessThanOrEqual(5);
  await detail.getByRole("button", { name: "取消分享" }).click();
  // UI-R69: compact macOS-style confirmation alert (380px wide, auto height).
  // CONS-R8 (SEL-A06): the confirmation dialog is named with the one verb 取消分享.
  await expect.poll(async () => Math.abs((await page.getByRole("dialog", { name: "取消 1 个分享？" }).boundingBox())!.width - 380)).toBeLessThanOrEqual(5);
});

test("155 primary action geometry", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/?scenario=share-external&chrome=hidden");
  const save = page.getByRole("button", { name: "保存到网盘" });
  await expect(save).toBeVisible();
  // CONS-R16: the shared button owns its size; the fixed 104 px of the page are gone.
  await box(save, 91, 32);
});
