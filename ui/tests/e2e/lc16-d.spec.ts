import { expect, test } from "@playwright/test";
import { shoot, signInAt } from "./helpers/lc15-pages";

for (const width of [1440, 980] as const) {
  test(`UI-70 clears the old toast and puts a later toast above the card at ${width}`, async ({ page }) => {
    await signInAt(page, width, "m5c-tar", "&tarName=server");
    await page.clock.pauseAt(new Date("2026-11-22T20:00:00+08:00"));
    /** The bar takes clicks once no second click can come (secondClick.ts), and the clock stands still here. */
    const choose = async (name: RegExp) => {
      const row = page.getByRole("option", { name });
      await expect.poll(async () => { await page.clock.runFor(200); return row.count(); }).toBeGreaterThan(0);
      await row.click();
      await page.clock.runFor(600);
    };
    const packTravel = async () => {
      await choose(/旅行照片/);
      await page.getByRole("button", { name: "打包为 tar" }).click();
      await page.getByRole("dialog", { name: "打包为 tar" }).getByRole("button", { name: "打包" }).click();
      await page.clock.runFor(300);
    };
    const toast = page.locator(".mp-toast");
    const card = page.locator(".mp-batch-result");
    await packTravel();
    await expect(toast).toContainText("打包完成");
    await choose(/旅行照片\.tar/);
    await page.getByRole("button", { name: "解包为文件夹" }).click();
    await page.clock.runFor(300);
    await expect(toast).toContainText("已解包 1 项");

    await page.getByRole("option", { name: /外来归档\.tar/ }).click({ button: "right" });
    await page.getByRole("menuitem", { name: "解包为文件夹" }).click();
    await page.clock.runFor(300);
    await expect(card).toContainText("失败 1 项");
    await expect(toast).toHaveCount(0);
    await shoot(page, `lc16-d-batch-replaces-toast-${width}.png`);

    await packTravel();
    await expect(toast).toContainText("打包完成");
    await expect(card).toBeVisible();
    await expect.poll(async () => {
      const [toastBox, cardBox] = await Promise.all([toast.boundingBox(), card.boundingBox()]);
      return toastBox && cardBox ? cardBox.y - (toastBox.y + toastBox.height) : -1;
    }).toBeGreaterThanOrEqual(0);
    await shoot(page, `lc16-d-toast-above-batch-${width}.png`);
  });
}
