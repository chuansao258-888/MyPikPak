import { expect, test, type Page } from "@playwright/test";

async function signInM7b(page: Page, query = "", width = 1440, height = 900) {
  await page.setViewportSize({ width, height });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto(`/?scenario=m7b&chrome=hidden&delayMs=0${query}`);
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
}

test("AccountDialog matches 960x490 without overflow across default/partial/unavailable and handles 188 -> 189 logout", async ({ page }) => {
  for (const mode of ["default", "partial", "unavailable"]) {
    await signInM7b(page, `&accountMode=${mode}`);
    await page.getByRole("button", { name: "账号" }).click();
    const dialog = page.getByRole("dialog", { name: "账号与安全" });
    await expect(dialog).toBeVisible();
    const box = await dialog.boundingBox();
    expect(Math.round(box!.width)).toBe(960);
    expect(Math.round(box!.height)).toBe(490);
    const hasOverflow = await dialog.locator(".mp-account-body").evaluate(
      (el) => el.scrollHeight > el.clientHeight,
    );
    expect(hasOverflow).toBe(false);
    await page.keyboard.press("Escape");
  }

  await signInM7b(page, "&webManagement=0");
  await expect(page.getByRole("button", { name: "退出登录" })).toHaveCount(0);
  await page.getByRole("button", { name: "账号" }).click();
  const dialog = page.getByRole("dialog", { name: "账号与安全" });
  await expect(dialog.getByRole("button", { name: "在网页版管理" })).toHaveCount(0);

  await dialog.getByRole("button", { name: "查看传输配额" }).click();
  await expect(page.getByRole("progressbar", { name: "云盘空间配额" })).toHaveAttribute("aria-valuenow", "13");
  await page.getByRole("dialog", { name: "传输配额详情" }).getByRole("button", { name: "关闭" }).first().click();

  await dialog.getByRole("button", { name: "退出当前账号" }).click();
  const confirm = page.getByRole("dialog", { name: "退出登录？" });
  await expect(confirm.getByText("本地传输已结束，确认退出登录？")).toBeVisible();
  await confirm.getByRole("button", { name: "退出登录" }).click();

  // R14: after the logout confirm the 189 window shows the main login page directly.
  await expect(page.getByRole("heading", { name: "登录" })).toBeVisible();
  await expect(page.getByRole("button", { name: "使用 Google 登录" })).toBeVisible();
  await expect(page.locator(".mp-signed-out-card")).toHaveCount(0);
});

test("UI-L2 logout lands on the main login page", async ({ page }) => {
  await signInM7b(page);
  await page.getByRole("button", { name: "账号" }).click();
  const dialog = page.getByRole("dialog", { name: "账号与安全" });
  await dialog.getByRole("button", { name: "退出当前账号" }).click();
  const confirm = page.getByRole("dialog", { name: "退出登录？" });
  await confirm.getByRole("button", { name: "退出登录" }).click();

  await expect(page.getByRole("button", { name: "使用 Google 登录" })).toBeVisible();
  await expect(page.getByRole("heading", { name: "登录" })).toBeVisible();
  await expect(page.locator(".mp-signed-out-card")).toHaveCount(0);
  await expect(page.getByRole("button", { name: "重新登录" })).toHaveCount(0);
});

test("AccountDialog fits narrow 980x700 viewport, shows 333 on active transfers, and m7b has full nav", async ({ page }) => {
  await signInM7b(page, "&accountMode=quota-unavailable&activeTransfers=1", 980, 700);
  await expect(page.getByRole("button", { name: "最近添加" })).toBeVisible();
  await expect(page.getByRole("button", { name: "已加星标" })).toBeVisible();
  await expect(page.getByRole("button", { name: "回收站" })).toBeVisible();
  await expect(page.getByRole("button", { name: "我的分享" })).toBeVisible();

  await page.getByRole("button", { name: "账号" }).click();
  const dialog = page.getByRole("dialog", { name: "账号与安全" });
  await expect(dialog.getByRole("button", { name: "在网页版管理" })).toBeVisible();
  const box = await dialog.boundingBox();
  expect(box!.width).toBeLessThanOrEqual(980 - 32);

  await dialog.getByRole("button", { name: "退出当前账号" }).click();
  const confirm = page.getByRole("dialog", { name: "退出登录？" });
  await expect(confirm.getByText(/退出后将暂停 \d+ 个本地传输/)).toBeVisible();
});
