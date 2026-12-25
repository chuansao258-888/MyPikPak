// Live-check round 016, lane A: the end of a pack and an unpack, the path bar, the picker search.
import { expect, test, type Page } from "@playwright/test";
import { shoot, signInAt } from "./helpers/lc15-pages";

/** The accessible name of a row holds its size and date too, so the title of the name decides. */
const row = (page: Page, name: string) =>
  page.getByRole("option").filter({ has: page.getByTitle(name, { exact: true }) });
const notice = (page: Page) => page.locator(".mp-batch-result");
const fold = (page: Page) => page.getByRole("button", { name: "展开上级目录" });

async function pack(page: Page, name: string) {
  await row(page, name).click();
  await page.getByRole("button", { name: "打包为 tar" }).click();
  await page.getByRole("dialog", { name: "打包为 tar" }).getByRole("button", { name: "打包" }).click();
}

for (const width of [1440, 980] as const) {
  test(`UI-56 a finished pack is a toast and a failed one the batch notice, without a panel, at ${width}`, async ({ page }) => {
    await signInAt(page, width, "m5c-tar", "&tarName=server");
    await pack(page, "旅行照片");
    await expect(page.getByText("打包完成", { exact: true })).toBeVisible();
    await expect(page.getByRole("button", { name: "查看", exact: true })).toBeVisible();
    await expect(row(page, "旅行照片.tar")).toBeVisible();
    await expect(notice(page)).toHaveCount(0);
    await expect(page.getByText("打包任务")).toHaveCount(0);
    await shoot(page, `lc16-a-pack-done-${width}.png`);

    await pack(page, "空归档夹");
    await expect(notice(page)).toContainText("失败 1 项");
    await expect(notice(page)).toContainText("空归档夹");
    await expect(notice(page).getByText("空文件夹不能打包")).toBeVisible();
    await expect(notice(page).getByRole("button", { name: "仅重试失败项" })).toHaveCount(0);
    await shoot(page, `lc16-a-pack-failed-${width}.png`);
    // It stays until the user closes it.
    await notice(page).getByRole("button", { name: "关闭" }).click();
    await expect(notice(page)).toHaveCount(0);
    await expect(row(page, "空归档夹")).toBeVisible();
  });

  test(`LC-56 an archive becomes a folder again in place, a foreign one stays with a reason, at ${width}`, async ({ page }) => {
    await signInAt(page, width, "m5c-tar", "&tarName=server");
    await pack(page, "旅行照片");
    await row(page, "旅行照片.tar").click();
    await shoot(page, `lc16-a-unpack-bar-${width}.png`);
    await page.getByRole("button", { name: "解包为文件夹" }).click();
    await expect(row(page, "旅行照片")).toBeVisible();
    await expect(page.getByText("已解包 1 项")).toBeVisible();
    await row(page, "旅行照片").dblclick();
    await expect(row(page, "海岸与灯塔")).toBeVisible();
    await page.getByRole("navigation", { name: "目录路径" }).getByRole("button", { name: "全部文件" }).click();

    await row(page, "外来归档.tar").click({ button: "right" });
    await page.getByRole("menuitem", { name: "解包为文件夹" }).click();
    await expect(notice(page).getByText("只能解包由「打包为 tar」生成的文件")).toBeVisible();
    await expect(row(page, "外来归档.tar")).toBeVisible();
    await shoot(page, `lc16-a-unpack-refused-${width}.png`);
  });

  test(`UI-58 the path folds by its width, not by its depth, at ${width}`, async ({ page }) => {
    await signInAt(page, width, "long-title");
    const crumbs = page.locator(".mp-breadcrumb-row:visible .mp-crumb-item");
    for (const name of [/2026 夏季归档/, /海岸与灯塔/, /精选原片/]) await page.getByRole("option", { name }).dblclick();
    // Four levels fit at both widths.
    await expect(crumbs).toHaveCount(4);
    await expect(fold(page)).toHaveCount(0);

    for (const name of [/待修图/, /导出样张/]) await page.getByRole("option", { name }).dblclick();
    await expect(row(page, "最终成片_4K.mp4")).toBeVisible();
    await expect(crumbs).toHaveCount(width === 1440 ? 6 : 2);
    await expect(fold(page)).toHaveCount(width === 1440 ? 0 : 1);
    await shoot(page, `lc16-a-path-${width}.png`);

    // The same path answers again when the window changes.
    await page.setViewportSize({ width: width === 1440 ? 980 : 1440, height: 800 });
    await expect(crumbs).toHaveCount(width === 1440 ? 2 : 6);
    await expect(fold(page)).toHaveCount(width === 1440 ? 1 : 0);
  });

  test(`LC-53 a grey hit says why, and nothing is confirmed without a chosen hit, at ${width}`, async ({ page }) => {
    await signInAt(page, width, "m7b");
    await row(page, "旅行照片").click({ button: "right" });
    await page.getByRole("menuitem", { name: "移动到", exact: true }).click();
    const picker = page.getByRole("dialog", { name: "移动到" });
    const confirm = picker.getByRole("button", { name: "移动到此处" });
    await picker.getByRole("textbox", { name: "搜索文件夹" }).fill("海岸与灯塔");

    const below = picker.getByTitle("全部文件 / 旅行照片 / 海岸与灯塔");
    const elsewhere = picker.getByTitle("全部文件 / 2026 夏季归档 / 海岸与灯塔");
    await expect(below.getByText("不能移动或复制到当前或当前子目录下")).toBeVisible();
    await expect(elsewhere.getByText("不能移动或复制到当前或当前子目录下")).toHaveCount(0);
    await expect(picker.getByText("当前位置：全部文件")).toBeVisible();
    await expect(confirm).toBeDisabled();
    // Both lines stay inside the row.
    const clipped = await below.getByRole("option").evaluate((node) => node.scrollHeight - node.clientHeight);
    expect(clipped).toBeLessThanOrEqual(0);
    await shoot(page, `lc16-a-picker-${width}.png`);

    await elsewhere.getByRole("option").click();
    await expect(confirm).toBeEnabled();
    await picker.getByRole("textbox", { name: "搜索文件夹" }).fill("海岸");
    await expect(confirm).toBeDisabled();
  });
}
