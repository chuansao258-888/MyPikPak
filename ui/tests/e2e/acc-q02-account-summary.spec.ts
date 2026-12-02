import { expect, test, type Page } from "@playwright/test";

// ACC-Q02: the account dialog reads the app-level summary, so opening it adds no read.
async function signInM7b(page: Page) {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("/?scenario=m7b&chrome=hidden&delayMs=0");
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
  await expect(page.locator(".mp-sidebar-quota-value strong")).toHaveText("128 GB");
}

const summaryCalls = (page: Page) =>
  page.evaluate(() => window.previewAccountQuota?.calls.getSecuritySummary ?? -1);

test("ACC-Q02 fake port summary read count stays flat across two account dialog cycles", async ({ page }) => {
  await signInM7b(page);
  const afterSignIn = await summaryCalls(page);
  expect(afterSignIn).toBe(1);

  const dialog = page.getByRole("dialog", { name: "账号与安全" });
  for (let cycle = 0; cycle < 2; cycle += 1) {
    await page.getByRole("button", { name: "账号" }).click();
    await expect(dialog).toBeVisible();
    await expect(dialog.getByText("高级会员")).toBeVisible();
    await expect(dialog.getByText("138****8888")).toBeVisible();
    expect(await summaryCalls(page)).toBe(afterSignIn);

    await page.keyboard.press("Escape");
    await expect(dialog).toHaveCount(0);
    expect(await summaryCalls(page)).toBe(afterSignIn);
  }
});
