import path from "node:path";
import { expect, test } from "@playwright/test";
import { beginShare, chooseExpiration, openM6, sharesNav } from "./m6-helpers";
import { openM4 } from "./m4-helpers";
import { expectDialogCentred } from "./helpers/dialog";

test("capability-off preview hides both share entry points", async ({ page }) => {
  await openM4(page, "normal");
  await page.getByRole("option", { name: /海边日记/ }).click();
  await expect(page.getByRole("button", { name: "分享", exact: true })).toHaveCount(0);
  await expect(sharesNav(page)).toHaveCount(0);
  expect(await page.evaluate(() => window.previewShareCalls)).toBeUndefined();
});

test("custom-date password share and clipboard fallback reuse the created result", async ({ page }) => {
  await openM6(page, "clipboard-failure");
  const create = await beginShare(page);
  await expectDialogCentred(page, create);
  await chooseExpiration(page, create, "自定义日期");
  await expect(create.getByRole("button", { name: "2026年11月21日" })).toBeDisabled();
  await create.getByRole("button", { name: "2026年11月23日" }).click();
  await create.getByRole("switch", { name: "密码" }).click();
  await expect(create.getByText("访问此分享需要密码")).toBeVisible();
  await create.getByRole("button", { name: "创建分享" }).click();
  const success = page.getByRole("dialog", { name: "分享链接创建成功" });
  await expectDialogCentred(page, success);
  await expect(success).toContainText("2026年11月23日");
  await expect(success).toContainText("未能写入剪贴板");
  await success.getByRole("button", { name: "复制链接", exact: true }).last().click();
  await expect(success).toContainText("分享链接和密码已复制到剪贴板");
  expect(await page.evaluate(() => ({ create: window.previewShareCalls?.create.length, copy: window.previewShareCalls?.copy })))
    .toEqual({ create: 1, copy: 1 });
  await success.getByRole("button", { name: "取消" }).click();
  await sharesNav(page).click();
  await expect(page.getByRole("button", { name: "新建分享 1 个文件", exact: true })).toBeVisible();
});

test("unknown creation is observed once and never resubmitted", async ({ page }) => {
  await openM6(page, "create-unknown");
  const create = await beginShare(page);
  await expectDialogCentred(page, create);
  await create.getByRole("button", { name: "创建分享" }).click();
  await expect(create.getByRole("button", { name: "创建分享" })).toBeDisabled();
  await create.getByRole("button", { name: "重新核对" }).click();
  await expect(create).toContainText("已核对分享创建成功");
  expect(await page.evaluate(() => ({ create: window.previewShareCalls?.create.length, reconcile: window.previewShareCalls?.reconcile })))
    .toEqual({ create: 1, reconcile: 1 });
});

for (const viewport of [{ width: 1440, height: 900 }, { width: 980, height: 720 }]) {
  test(`LC-8 the card keeps the file size after creation at ${viewport.width}`, async ({ page }) => {
    await openM6(page, "create-no-size");
    await page.setViewportSize(viewport);
    const create = await beginShare(page);
    await expect(create.locator(".mp-share-summary p")).toHaveText("603.0 MB");
    await create.getByRole("button", { name: "创建分享" }).click();
    const success = page.getByRole("dialog", { name: "分享链接创建成功" });
    await expect(success.locator(".mp-share-summary p")).toHaveText("603.0 MB");
    await page.screenshot({
      path: path.resolve(import.meta.dirname, `../../dist/playwright/lc15/share-created-${viewport.width}.png`), animations: "disabled",
    });
  });
}
