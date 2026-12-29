import { expect, test } from "@playwright/test";
import { applyAppearance, expectReadable, paintWallpaper } from "./helpers/appearance";
import { signInAt } from "./helpers/lc15-pages";

// LC-121: the action of the short notice is blue and readable at every transparency, over a light and a dark wallpaper.
for (const width of [1440, 980]) {
  test(`lc121 the action of a notice stays blue at ${width}`, async ({ page }, testInfo) => {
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
    const dark = await paintWallpaper(page, ["#6d4531", "#2c2a29"], "rgba(255, 255, 255, 0.35)");
    await page.mouse.move(2, 2);
    await action.focus();
    for (const [name, src] of [["own", own], ["dark", dark]] as const) {
      for (const transparency of [0, 50, 100]) {
        const where = `${name} transparency=${transparency}`;
        await applyAppearance(page, src, 95, transparency);
        const [red, , blue] = await action.evaluate((button) => getComputedStyle(button).color.match(/[\d.]+/g)!.map(Number));
        expect(blue! - red!, `${where}: the action is blue`).toBeGreaterThan(70);
        const [card, box] = [await toast.boundingBox(), await action.boundingBox()];
        expect(card!.x + card!.width - box!.x - box!.width, `${where}: the action ends inside the notice`).toBeGreaterThanOrEqual(8);
        await expectReadable(page, [".mp-toast-text", ".mp-toast .mp-btn"], where);
        await page.screenshot({ path: testInfo.outputPath(`notice-${width}-${name}-t${transparency}.png`), animations: "disabled" });
      }
    }
  });
}
