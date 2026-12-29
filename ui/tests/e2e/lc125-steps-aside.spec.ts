import { expect, test } from "@playwright/test";
import { applyAppearance } from "./helpers/appearance";
import { importDemoWorks } from "./helpers/lc15-pages";

const VIEWPORTS = [
  { width: 1440, height: 900 },
  { width: 980, height: 720 },
] as const;

for (const vp of VIEWPORTS) {
  test(`lc125 upload steps aside at ${vp.width} with transparency 100`, async ({ page }, testInfo) => {
    await page.setViewportSize(vp);
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/?scenario=m5a-uploads&chrome=hidden&delayMs=250");
    await page.getByRole("button", { name: "使用 Google 登录" }).click();
    await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
    const wp = (await page.locator(".mp-wallpaper-img").getAttribute("src")) ?? "";
    if (wp) await applyAppearance(page, wp, 95, 100);

    await page.getByRole("button", { name: "上传", exact: true }).click();
    await page.getByRole("menuitem", { name: "上传文件", exact: true }).click();
    const dialog = page.getByRole("dialog", { name: "确认上传" });
    await expect(dialog).toBeVisible();
    await dialog.getByRole("button", { name: /开始上传/ }).click();

    await expect(dialog).toHaveCount(0);
    await page.screenshot({ path: testInfo.outputPath(`upload-after-press-${vp.width}-t100.png`), animations: "disabled" });
    await expect(page.locator(".mp-toast")).toBeVisible({ timeout: 5000 });
    await page.screenshot({ path: testInfo.outputPath(`upload-notice-${vp.width}-t100.png`), animations: "disabled" });
  });

  test(`lc125 tar steps aside at ${vp.width} with transparency 100`, async ({ page }, testInfo) => {
    await page.setViewportSize(vp);
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/?scenario=m5c-tar&chrome=hidden&delayMs=250");
    await page.getByRole("button", { name: "使用 Google 登录" }).click();
    await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
    const wp = (await page.locator(".mp-wallpaper-img").getAttribute("src")) ?? "";
    if (wp) await applyAppearance(page, wp, 95, 100);

    await page.getByRole("option", { name: "旅行照片" }).click();
    await page.getByRole("button", { name: "打包为 tar" }).click();
    const dialog = page.getByRole("dialog", { name: "打包为 tar" });
    await expect(dialog).toBeVisible();
    await dialog.getByRole("button", { name: "打包" }).click();

    await expect(dialog).toHaveCount(0);
    await expect(page.getByRole("option", { name: /旅行照片/ })).toContainText("打包中…");
    await page.screenshot({ path: testInfo.outputPath(`tar-after-press-${vp.width}-t100.png`), animations: "disabled" });
    await expect(page.getByText("打包完成")).toBeVisible({ timeout: 5000 });
    await page.screenshot({ path: testInfo.outputPath(`tar-notice-${vp.width}-t100.png`), animations: "disabled" });
  });

  test(`lc125 archive extract steps aside at ${vp.width}`, async ({ page }, testInfo) => {
    await page.setViewportSize(vp);
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/?scenario=m5b&chrome=hidden&delayMs=250");
    await page.getByRole("button", { name: "使用 Google 登录" }).click();
    await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();

    await page.getByRole("option", { name: /配乐参考\.zip/ }).dblclick();
    await expect(page.getByRole("heading", { name: "归档包.zip", exact: true })).toBeVisible();
    await page.getByRole("button", { name: "解压", exact: true }).click();
    const picker = page.getByRole("dialog", { name: "选择解压位置" });
    await expect(picker).toBeVisible();
    await picker.getByRole("option", { name: "旅行照片", exact: true }).click();
    await picker.getByRole("button", { name: "解压到此处", exact: true }).click();
    const panel = page.getByRole("region", { name: "在线解压" });
    await expect(panel).toBeVisible();
    await panel.getByRole("button", { name: "确认解压" }).click();

    await expect(panel).toHaveCount(0);
    await page.screenshot({ path: testInfo.outputPath(`archive-after-press-${vp.width}.png`), animations: "disabled" });
    await expect(page.getByText(/解压任务|正在开始…/)).toBeVisible({ timeout: 5000 });
  });

  test(`lc125 collection picker steps aside at ${vp.width} with transparency 100`, async ({ page }, testInfo) => {
    await page.setViewportSize(vp);
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/?scenario=m7b&chrome=hidden&delayMs=250");
    await page.getByRole("button", { name: "使用 Google 登录" }).click();
    await page.getByRole("button", { name: "全部文件", exact: true }).click();
    const wp = (await page.locator(".mp-wallpaper-img").getAttribute("src")) ?? "";
    if (wp) await applyAppearance(page, wp, 95, 100);

    const firstRow = page.getByRole("option").first();
    await firstRow.click({ button: "right" });
    await page.getByRole("menuitem", { name: "加入片单", exact: true }).click();
    await page.getByRole("menuitem", { name: "选择片单…", exact: true }).click();
    const dialog = page.getByRole("dialog", { name: "加入片单" });
    await expect(dialog).toBeVisible();
    await dialog.getByRole("textbox", { name: "新片单名称" }).fill("测试片单");
    await dialog.getByRole("button", { name: "新建片单", exact: true }).click();
    await expect(dialog.getByRole("checkbox", { name: "测试片单" })).toBeChecked();
    await dialog.getByRole("button", { name: "完成", exact: true }).click();

    await expect(dialog).toHaveCount(0);
    await page.screenshot({ path: testInfo.outputPath(`collection-after-press-${vp.width}-t100.png`), animations: "disabled" });
    await expect(page.locator(".mp-toast")).toBeVisible({ timeout: 5000 });
    await page.screenshot({ path: testInfo.outputPath(`collection-notice-${vp.width}-t100.png`), animations: "disabled" });
  });

  test(`lc125 tag rename steps aside and reopens with typed name at ${vp.width}`, async ({ page }, testInfo) => {
    await page.setViewportSize(vp);
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/?scenario=library&chrome=hidden&lc125FailTagRename=1");
    await page.getByRole("button", { name: "使用 Google 登录" }).click();
    await page.getByRole("button", { name: "影库", exact: true }).click();
    await importDemoWorks(page, vp.width);
    await page.locator(".mp-library-sticky .mp-segmented").getByRole("button", { name: "标签", exact: true }).click();
    const firstTag = page.locator(".mp-lib-tag-row").first();
    await expect(firstTag).toBeVisible();
    await firstTag.click({ button: "right" });
    await page.getByRole("menuitem", { name: "重命名…" }).click();
    const dialog = page.getByRole("dialog", { name: "重命名标签" });
    await expect(dialog).toBeVisible();
    await expect(dialog.getByRole("textbox")).toBeFocused();
    await dialog.getByRole("textbox").fill("改名测试");
    await expect(dialog.getByRole("textbox")).toHaveValue("改名测试");
    await dialog.getByRole("button", { name: "重命名标签" }).click();

    await expect(dialog).toHaveCount(0);
    await page.screenshot({ path: testInfo.outputPath(`tag-rename-after-press-${vp.width}.png`), animations: "disabled" });
    await expect(page.getByText(/没有改名/)).toBeVisible({ timeout: 5000 });
    await page.screenshot({ path: testInfo.outputPath(`tag-rename-failure-notice-${vp.width}.png`), animations: "disabled" });
    await page.getByRole("button", { name: "查看" }).click();
    const reopened = page.getByRole("dialog", { name: "重命名标签" });
    await expect(reopened).toBeVisible();
    await expect(reopened.getByRole("textbox")).toHaveValue("改名测试");
    await page.screenshot({ path: testInfo.outputPath(`tag-rename-reopened-${vp.width}.png`), animations: "disabled" });
  });

  test(`lc125 two uploads with taken names show question and notice at ${vp.width}`, async ({ page }, testInfo) => {
    await page.setViewportSize(vp);
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/?scenario=m5a-uploads&chrome=hidden&lc125Conflict=1&delayMs=1500");
    await page.getByRole("button", { name: "使用 Google 登录" }).click();
    await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();

    // Submit first upload.
    await page.getByRole("button", { name: "上传", exact: true }).click();
    await page.getByRole("menuitem", { name: "上传文件", exact: true }).click();
    const firstConfirm = page.getByRole("dialog", { name: "确认上传" });
    await expect(firstConfirm).toBeVisible();
    await firstConfirm.getByRole("button", { name: /开始上传/ }).click();
    await expect(firstConfirm).toHaveCount(0);

    // Submit second upload before first collision check resolves.
    await page.getByRole("button", { name: "上传", exact: true }).click();
    await page.getByRole("menuitem", { name: "上传文件", exact: true }).click();
    const secondConfirm = page.getByRole("dialog", { name: "确认上传" });
    await expect(secondConfirm).toBeVisible();
    await secondConfirm.getByRole("button", { name: /开始上传/ }).click();
    await expect(secondConfirm).toHaveCount(0);

    await expect(page.getByRole("dialog", { name: "存在同名文件" })).toBeVisible({ timeout: 10000 });
    await expect(page.getByText("有同名文件，等你选择")).toBeVisible({ timeout: 10000 });
    await page.screenshot({ path: testInfo.outputPath(`upload-two-conflicts-${vp.width}.png`), animations: "disabled" });
  });
}
