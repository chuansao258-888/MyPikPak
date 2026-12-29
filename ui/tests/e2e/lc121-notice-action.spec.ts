import { expect, test } from "@playwright/test";
import { applyAppearance, expectReadable } from "./helpers/appearance";
import { signInAt } from "./helpers/lc15-pages";

// LC-121: the action of the short notice looks like a button at every transparency of the settings page.
for (const width of [1440, 980]) {
  test(`lc121 the action of a notice looks like a button at ${width}`, async ({ page }, testInfo) => {
    await signInAt(page, width, "m7a", "&shareMode=normal-save");
    await page.getByRole("textbox", { name: "搜索云盘文件、文件夹" }).click();
    await page.getByRole("button", { name: /^打开分享/ }).click();
    const code = page.getByRole("dialog", { name: "打开分享" }).getByRole("textbox").first();
    await code.fill("PIKPAK155");
    await code.press("Enter");
    await page.getByRole("option", { name: /行程计划/ }).click();
    await page.getByRole("button", { name: "保存到网盘" }).click();
    const dialog = page.getByRole("dialog", { name: "保存到网盘" });
    await dialog.getByRole("option").first().click();
    await dialog.getByRole("button", { name: "保存到此处" }).click();

    const toast = page.locator(".mp-toast");
    const action = toast.getByRole("button", { name: "查看文件夹", exact: true });
    await action.hover();
    const own = (await page.locator(".mp-wallpaper-img").getAttribute("src"))!;
    for (const transparency of [0, 50, 100]) {
      await applyAppearance(page, own, 95, transparency);
      const look = await action.evaluate((button) => {
        const card = button.closest(".mp-toast")!.getBoundingClientRect();
        const box = button.getBoundingClientRect();
        const canvas = document.createElement("canvas").getContext("2d", { willReadFrequently: true })!;
        canvas.fillStyle = getComputedStyle(button).backgroundColor;
        canvas.fillRect(0, 0, 1, 1);
        return { ground: canvas.getImageData(0, 0, 1, 1).data[3]! / 255, above: box.top - card.top, below: card.bottom - box.bottom, right: card.right - box.right };
      });
      expect(look.ground, `transparency=${transparency}`).toBeGreaterThan(0.6);
      expect(Math.min(look.above, look.below, look.right), `transparency=${transparency}`).toBeGreaterThanOrEqual(5);
      await expectReadable(page, [".mp-toast-text", ".mp-toast .mp-btn"], `transparency=${transparency}`);
      await page.screenshot({ path: testInfo.outputPath(`notice-${width}-t${transparency}.png`), animations: "disabled" });
    }
  });
}
