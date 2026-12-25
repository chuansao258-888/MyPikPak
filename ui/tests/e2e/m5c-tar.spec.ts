import path from "node:path";
import { expect, test, type Page } from "@playwright/test";
import { openM4 } from "./m4-helpers";

const VIEWPORTS = [{ width: 1440, height: 900 }, { width: 980, height: 720 }];
const SHOTS = path.resolve(import.meta.dirname, "../../dist/playwright/lc15");
const row = (page: Page, name: string) => page.getByRole("option", { name });
const tarAction = (page: Page) => page.getByRole("button", { name: "打包为 tar" });

test("tar pack ends in a toast, and a failure in the batch notice", async ({ page }) => {
  await openM4(page, "m5c-tar");
  // LC-5: only a folder can be packed.
  await row(page, "旅行照片").click();
  await tarAction(page).click();
  const dialog = page.getByRole("dialog", { name: "打包为 tar" });
  await dialog.getByRole("button", { name: "打包" }).click();
  await expect(page.getByText("打包完成")).toBeVisible();
  await expect(page.getByRole("button", { name: "查看" })).toBeVisible();
  await row(page, "异常测试目录").click();
  await tarAction(page).click();
  await page.getByRole("dialog", { name: "打包为 tar" }).getByRole("textbox").fill("失败.tar");
  await page.getByRole("dialog", { name: "打包为 tar" }).getByRole("button", { name: "打包" }).click();
  await expect(page.getByText("打包失败，请稍后重试")).toBeVisible();
});

for (const viewport of VIEWPORTS) {
  test(`LC-5 release card at ${viewport.width}: folders only, plain text, the row becomes the .tar file`, async ({ page }) => {
    await openM4(page, "m5c-tar", "&tarName=server");
    await page.setViewportSize(viewport);
    await row(page, "拍摄清单.pdf").click();
    await expect(page.locator(".mp-selection-bar[data-open='true']")).toBeVisible();
    await expect(tarAction(page)).toHaveCount(0);
    await row(page, "旅行照片").click({ modifiers: ["Control"] });
    await expect(tarAction(page)).toHaveCount(0);

    await row(page, "旅行照片").click();
    await tarAction(page).click();
    const card = page.getByRole("dialog", { name: "打包为 tar" });
    await expect(card.getByText("文件夹会在原位置变成一个 .tar 文件，文件名由服务器决定。")).toBeVisible();
    await expect(card.getByRole("textbox")).toHaveCount(0);
    await page.screenshot({ path: path.join(SHOTS, `tar-card-${viewport.width}.png`), animations: "disabled" });

    await card.getByRole("button", { name: "打包" }).click();
    await expect(card).toHaveCount(0);
    // No manual refresh: the drive change of the parent folder replaces the row.
    await expect(row(page, "旅行照片.tar")).toBeVisible();
    await expect(page.getByRole("option", { name: "旅行照片", exact: true })).toHaveCount(0);
    await page.screenshot({ path: path.join(SHOTS, `tar-converted-${viewport.width}.png`), animations: "disabled" });
  });
}
