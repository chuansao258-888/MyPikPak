import { expect, test, type Page } from "@playwright/test";

const collection = "私人影库";
const film = "电影作品 02";

async function openCollectionWork(page: Page) {
  await page.goto("/?scenario=col3-cinema&chrome=hidden&delayMs=0&driveTest=1", { timeout: 15_000 });
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
  await page.getByRole("button", { name: "影库", exact: true }).click();
  await page.getByRole("button", { name: "片单", exact: true }).click();
  const stage = page.locator(".mp-cinema-stage");
  await stage.getByRole("button", { name: new RegExp(`^${collection} .*部作品`) }).dblclick();
  await expect(stage.getByRole("heading", { name: collection, exact: true, level: 2 })).toBeVisible();
  const title = stage.locator(".mp-work-poster-title").getByText(film, { exact: true });
  await expect.poll(async () => {
    if (await title.count()) return true;
    await page.locator(".mp-collections-scroll").evaluate((element) => { element.scrollTop += Math.max(240, element.clientHeight - 160); });
    return false;
  }, { timeout: 10_000, intervals: [120] }).toBe(true);
  await title.dblclick();
  await expect(stage.getByRole("heading", { name: film, exact: true, level: 1 })).toBeVisible();
}

for (const width of [1440, 980]) {
  test(`lib2_1_reveal_does_not_white_screen at ${width}`, async ({ page }) => {
    const runtimeErrors: string[] = [];
    page.on("pageerror", (error) => runtimeErrors.push(error.stack ?? error.message));
    await page.setViewportSize({ width, height: width === 980 ? 720 : 900 });
    await page.emulateMedia({ reducedMotion: "reduce" });
    await openCollectionWork(page);
    const more = page.getByRole("button", { name: "更多", exact: true });
    await more.click();
    // UI-85: the menu stands clear of the row of buttons it opens from, above or below it.
    const reveal = page.getByRole("menuitem", { name: "打开所在文件夹", exact: true });
    await expect(reveal).toBeVisible();
    const [button, menu] = await Promise.all([more.boundingBox(), page.getByRole("menu").filter({ has: reveal }).boundingBox()]);
    expect(Math.max(menu!.y - (button!.y + button!.height), button!.y - (menu!.y + menu!.height))).toBeGreaterThanOrEqual(3.5);
    if (process.env.SHOT_OUT) await page.screenshot({ path: `${process.env.SHOT_OUT}/ui85-menu-${width}.png` });
    await reveal.click();
    // The folder of the work itself opens, not the one around it.
    await expect(page.getByRole("heading", { name: "电影作品 02", exact: true, level: 1 })).toBeVisible();
    const breadcrumbs = page.getByRole("navigation", { name: "目录路径" });
    await expect(breadcrumbs).toBeVisible();
    await expect(breadcrumbs).toContainText("电影作品 02");
    const files = page.getByRole("listbox", { name: "文件与文件夹列表" });
    await expect(files.getByRole("option", { name: /第 1 集\.mp4/ })).toBeVisible();
    await expect(files.getByRole("option", { name: /第 2 集\.mp4/ })).toBeVisible();
    expect(runtimeErrors).toEqual([]);
  });
}
