import { expect, test, type Page } from "@playwright/test";

async function openExternal(page: Page, mode: string) {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto(`/?scenario=share-external&chrome=hidden&shareMode=${mode}`);
  await expect(page.getByText("分享链接 · 预览，不会自动转存")).toBeVisible();
}
async function selectAndSave(page: Page) {
  await page.getByRole("option", { name: /行程计划/ }).click();
  await page.getByRole("option", { name: /旅行照片/ }).click({ modifiers: ["ControlOrMeta"] });
  await page.getByRole("button", { name: "保存到网盘" }).click();
  const picker = page.getByRole("dialog", { name: "保存到网盘" });
  await picker.getByRole("option", { name: /旅行照片/ }).click();
  await picker.getByRole("button", { name: "保存到此处" }).click();
}

test("external passcode gate and targeted partial retry use new request IDs", async ({ page }) => {
  await openExternal(page, "passcode");
  const passcode = page.getByLabel("提取码");
  await passcode.fill("1234");
  await page.getByRole("button", { name: "查看文件" }).click();
  await expect(page.getByText("提取码不正确，请重新输入。")).toBeVisible();
  await passcode.fill("2468");
  await page.getByRole("button", { name: "查看文件" }).click();
  await expect(page.getByRole("button", { name: "保存到网盘" })).toBeEnabled();
  expect(await page.evaluate(() => window.previewShareCalls?.save.length)).toBe(0);
  await selectAndSave(page);
  await expect(page.getByText("失败 1 项")).toBeVisible();
  await page.getByRole("button", { name: "仅重试失败项" }).click();
  await expect(page.getByText("已保存到「旅行照片」")).toBeVisible();
  const calls = await page.evaluate(() => window.previewShareCalls?.save);
  expect(calls?.map((call) => call.itemIds)).toEqual([["shared:preview:item-1", "shared:preview:item-2"], ["shared:preview:item-2"]]);
  expect(calls?.[0]?.requestId).not.toEqual(calls?.[1]?.requestId);
  await expect(page.locator("[data-content-revision]")).toHaveAttribute("data-content-revision", "2");
});

test("lost save receipt requires explicit read-only reconciliation", async ({ page }) => {
  await openExternal(page, "save-timeout");
  await selectAndSave(page);
  await expect(page.getByText("结果未知 2 项")).toBeVisible();
  await expect(page.getByRole("button", { name: "仅重试失败项" })).toHaveCount(0);
  await page.getByRole("button", { name: "重新核对" }).click();
  await expect(page.getByText("失败 1 项")).toBeVisible();
  expect(await page.evaluate(() => ({ saves: window.previewShareCalls?.save.length, reads: window.previewShareCalls?.reconcile })))
    .toEqual({ saves: 1, reads: 1 });
});

for (const [mode, message] of [["expired", "分享已过期"], ["revoked", "分享已撤销"], ["not_found", "分享不存在"]]) {
  test(`external ${mode} identifies unavailability and presents no save entry`, async ({ page }) => {
    await openExternal(page, mode!);
    await expect(page.getByRole("heading", { name: message })).toBeVisible();
    await expect(page.getByRole("button", { name: "保存到网盘" })).toHaveCount(0);
  });
}
