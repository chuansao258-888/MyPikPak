import { expect, test, type Page } from "@playwright/test";

async function signIn(page: Page, scenario: string, width: number) {
  await page.setViewportSize({ width, height: 900 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto(
    `/?scenario=${scenario}&chrome=hidden&delayMs=0&netSnapshots=1&netSnapshotDelayMs=2500`,
  );
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
}

const trashNav = (page: Page) =>
  page.getByRole("navigation").getByRole("button", { name: "回收站", exact: true });
const sharesNav = (page: Page) =>
  page.getByRole("navigation").getByRole("button", { name: "我的分享", exact: true });

async function openCloudTasks(page: Page) {
  await page.getByRole("button", { name: /云下载，\d+ 个活动任务/ }).hover();
  const panel = page.getByRole("region", { name: "传输摘要" });
  await expect(panel).toBeVisible();
  await panel.getByRole("button", { name: "完整传输", exact: true }).click();
  await expect(page.getByRole("heading", { name: "传输", exact: true })).toBeVisible();
}

for (const width of [1440, 980]) {
  test(`STU-B04 trash paints its snapshot then reconciles @ ${width}`, async ({ page }) => {
    await signIn(page, "m4-writes", width);
    await trashNav(page).click();

    await expect(page.getByRole("option", { name: /快照文件/ })).toBeVisible({ timeout: 1500 });
    await expect(page.getByText("正在读取回收站")).toHaveCount(0);

    await expect(page.getByRole("option", { name: /海边日记/ })).toBeVisible({ timeout: 8000 });
    await expect(page.getByRole("option", { name: /快照文件/ })).toHaveCount(0);
  });

  test(`STU-B04 shares paint their snapshot then reconcile @ ${width}`, async ({ page }) => {
    await signIn(page, "m7a", width);
    await sharesNav(page).click();

    const table = page.getByRole("table", { name: "分享列表" });
    await expect(table.getByText("快照分享.mp4")).toBeVisible({ timeout: 1500 });
    await expect(page.getByText("正在读取分享…")).toHaveCount(0);

    await expect(table.getByText("海边日记.mp4")).toBeVisible({ timeout: 8000 });
    await expect(table.getByText("快照分享.mp4")).toHaveCount(0);
  });

  test(`STU-B04 cloud tasks paint their snapshot then reconcile @ ${width}`, async ({ page }) => {
    await signIn(page, "m5b", width);
    await openCloudTasks(page);
    const list = page.getByRole("listbox", { name: "云任务列表" });

    await expect(list.getByText("快照任务.mkv")).toBeVisible({ timeout: 1500 });
    await expect(page.getByText("正在读取云任务")).toHaveCount(0);

    await expect(list.getByText("海边纪录片.mkv")).toBeVisible({ timeout: 8000 });
    await expect(list.getByText("快照任务.mkv")).toHaveCount(0);
  });
}