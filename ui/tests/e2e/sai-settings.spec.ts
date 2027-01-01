import { expect, test, type Page, type TestInfo } from "@playwright/test";
import { expectDialogCentred } from "./helpers/dialog";
import { signInAt } from "./helpers/lc15-pages";

// CLI-R2 and SAI-R12/R13: the two settings rows and the three notices of a run, at both widths.
const shot = (page: Page, info: TestInfo, name: string) =>
  page.screenshot({ path: info.outputPath(`${name}.png`), animations: "disabled" });

async function openSettings(page: Page) {
  await page.keyboard.press("Control+,");
  const dialog = page.getByRole("dialog", { name: "设置" });
  await expect(dialog).toBeVisible();
  await dialog.locator(".mp-setting-row").first().waitFor();
  return dialog;
}

for (const width of [1440, 980]) {
  test(`cli_r2 the switch ends 常规 and turns on in the press at ${width}`, async ({ page }, info) => {
    await signInAt(page, width, "m7b", "&settingsSaveDelayMs=3000");
    const dialog = await openSettings(page);
    const toggle = dialog.getByRole("switch", { name: "允许命令行控制" });
    await expect(toggle).toHaveAttribute("aria-checked", "false");
    await toggle.scrollIntoViewIfNeeded();
    await shot(page, info, `cli-off-${width}`);
    await toggle.click();
    await expect(toggle).toHaveAttribute("aria-checked", "true", { timeout: 500 });
  });

  test(`cli_r2 switch stays and sai_r13 row is away without storage commands at ${width}`, async ({ page }) => {
    await signInAt(page, width, "m7b", "&saiParts=absent");
    const dialog = await openSettings(page);
    await expect(dialog.getByRole("switch", { name: "开机自动启动" })).toBeVisible();
    await expect(dialog.getByRole("switch", { name: "允许命令行控制" })).toHaveAttribute("aria-checked", "false");
    await dialog.getByRole("button", { name: "下载到 PC" }).click();
    await expect(dialog.getByText("下载前询问保存位置")).toBeVisible();
    await expect(dialog.getByText("AI 字幕模型")).toHaveCount(0);
  });

  test(`sai_r13 delete closes in the press and tells the result at ${width}`, async ({ page }, info) => {
    await signInAt(page, width, "m7b", "&saiParts=busy&saiDeleteDelayMs=1500");
    const dialog = await openSettings(page);
    await dialog.getByRole("button", { name: "下载到 PC" }).click();
    const remove = dialog.getByRole("button", { name: "删除", exact: true });
    await remove.scrollIntoViewIfNeeded();
    await shot(page, info, `sai-row-${width}`);
    await remove.click();
    const confirm = page.getByRole("dialog", { name: "删除 AI 字幕模型？" });
    await expect(confirm.getByText("正在进行的翻译会一起停止。", { exact: false })).toBeVisible();
    await expectDialogCentred(page, confirm);
    await shot(page, info, `sai-confirm-${width}`);
    await confirm.getByRole("button", { name: "删除" }).click();
    await expect(confirm).toHaveCount(0, { timeout: 1000 });
    await expect(dialog.getByText("AI 字幕模型")).toHaveCount(0, { timeout: 1000 });
    await expect(dialog).toBeVisible();
    await expect(page.getByText("已删除 AI 字幕模型")).toBeVisible();
    await shot(page, info, `sai-deleted-${width}`);
  });

  test(`sai_r13 a failed delete brings the row back at ${width}`, async ({ page }) => {
    await signInAt(page, width, "m7b", "&saiDeleteFail=1");
    const dialog = await openSettings(page);
    await dialog.getByRole("button", { name: "下载到 PC" }).click();
    await dialog.getByRole("button", { name: "删除", exact: true }).click();
    await page.getByRole("dialog", { name: "删除 AI 字幕模型？" }).getByRole("button", { name: "删除" }).click();
    await expect(page.getByText("没能删除 AI 字幕模型，请重试")).toBeVisible();
    await expect(dialog.getByText("AI 字幕模型", { exact: true })).toBeVisible();
  });

  for (const [kind, text] of [["continues", "字幕继续在后台翻译"], ["done", "字幕已生成"], ["failed", "字幕没有生成完"]] as const) {
    test(`sai_r12 the ${kind} notice at ${width}`, async ({ page }, info) => {
      await signInAt(page, width, "m7b", `&saiNotice=${kind}`);
      const notice = page.locator(".mp-toast").filter({ hasText: text });
      await expect(notice).toBeVisible();
      await shot(page, info, `sai-notice-${kind}-${width}`);
      if (kind !== "continues") return;
      await notice.getByRole("button", { name: "停止" }).click();
      await expect(notice).toHaveCount(0);
    });
  }
}
