import { expect, test } from "@playwright/test";

test.use({ locale: "zh-CN", reducedMotion: "reduce" });

async function openLogin(
  page: import("@playwright/test").Page,
  scenario: string,
  viewport = { width: 1440, height: 900 },
) {
  await page.setViewportSize(viewport);
  await page.goto(`/?scenario=${scenario}&chrome=hidden&delayMs=0`);
  await expect(page.locator('.mp-login-screen[data-login-motion="idle"]')).toBeVisible();
}

for (const viewport of [
  { width: 1440, height: 900 },
  { width: 980, height: 720 },
]) {
  test(`UI-L1 phone password FieldShell matches the phone Input surface at ${viewport.width}px`, async ({ page }) => {
    await openLogin(page, "normal", viewport);
    await page.getByRole("button", { name: "手机", exact: true }).click();
    await page.getByRole("tab", { name: "密码" }).click();
    const shell = page.locator("#mp-login-panel-password .mp-field-shell");
    await expect(shell).toBeVisible();
    const readStyles = (selector: string) => page.locator(selector).evaluate((node) => {
      const style = getComputedStyle(node);
      return {
        borderTopColor: style.borderTopColor,
        borderTopWidth: style.borderTopWidth,
        backgroundColor: style.backgroundColor,
        borderRadius: style.borderRadius,
        height: style.height,
      };
    });
    const phone = await readStyles("#mp-login-pw-phone");
    const password = await readStyles("#mp-login-panel-password .mp-field-shell");
    expect(password).toEqual(phone);
  });
}

test("UI-L1 login main page shows providers and quick operations", async ({ page }) => {
  await openLogin(page, "normal");
  const card = page.locator(".mp-login-card");
  await expect(card).toBeVisible();
  await expect(page.getByRole("button", { name: "使用 Google 登录" })).toBeVisible();
  await expect(page.getByRole("button", { name: "使用 Facebook 登录" })).toBeVisible();
  await expect(page.getByRole("button", { name: "使用 Apple 登录" })).toBeVisible();
  await expect(page.getByRole("button", { name: "手机", exact: true })).toBeVisible();
  await expect(page.getByRole("button", { name: "邮箱", exact: true })).toBeVisible();
  await expect(page.getByRole("button", { name: "扫码", exact: true })).toBeVisible();
});

test("UI-L1 phone subpage has code and password tabs, QR back cancels the active attempt", async ({ page }) => {
  await openLogin(page, "normal");
  await page.getByRole("button", { name: "手机", exact: true }).click();
  await expect(page.getByRole("tab", { name: "验证码" })).toHaveAttribute("aria-selected", "true");
  await expect(page.getByRole("tab", { name: "密码" })).toBeVisible();
  await page.getByRole("tab", { name: "密码" }).click();
  await expect(page.getByRole("tab", { name: "密码" })).toHaveAttribute("aria-selected", "true");
  await expect(page.getByRole("textbox", { name: "密码" })).toBeVisible();
  await page.getByRole("button", { name: "返回" }).click();
  await expect(page.getByRole("button", { name: "使用 Google 登录" })).toBeVisible();

  await page.getByRole("button", { name: "扫码", exact: true }).click();
  await expect(page.locator(".mp-login-qr-svg svg")).toBeVisible();
  await page.getByRole("button", { name: "返回" }).click();
  await expect(page.getByRole("button", { name: "使用 Google 登录" })).toBeVisible();
  // Re-entering the QR page starts a fresh attempt with a new code
  await page.getByRole("button", { name: "扫码", exact: true }).click();
  await expect(page.locator(".mp-login-qr-svg svg")).toBeVisible();
});

test("UI-L2 wrong code keeps the countdown and retries inline, then succeeds", async ({ page }) => {
  await openLogin(page, "lgn-phone-wrong-code");
  await page.getByRole("button", { name: "手机", exact: true }).click();
  await page.getByRole("textbox", { name: "手机号" }).fill("+005550102030");
  await page.getByRole("button", { name: "获取验证码" }).click();
  const timer = page.getByRole("timer");
  await expect(timer).toContainText("秒后可重新发送");

  await page.getByRole("textbox", { name: "验证码" }).fill("000000");
  await page.getByRole("button", { name: "验证并登录" }).click();
  await expect(page.getByRole("alert")).toContainText("授权未获得批准");
  await expect(timer).toBeVisible();
  await expect(page.getByRole("textbox", { name: "手机号" })).toHaveValue("+005550102030");

  await page.getByRole("textbox", { name: "验证码" }).fill("123456");
  await page.getByRole("button", { name: "验证并登录" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
});

test("UI-L2 unregistered phone returns to main with the R2 notice", async ({ page }) => {
  await openLogin(page, "lgn-phone-unregistered");
  await page.getByRole("button", { name: "手机", exact: true }).click();
  await page.getByRole("textbox", { name: "手机号" }).fill("+005550102030");
  await page.getByRole("button", { name: "获取验证码" }).click();
  await page.getByRole("textbox", { name: "验证码" }).fill("654321");
  await page.getByRole("button", { name: "验证并登录" }).click();
  await expect(page.getByRole("alert")).toContainText("该手机号尚未注册 PikPak，请先在官方 App 注册");
  await expect(page.getByRole("button", { name: "使用 Google 登录" })).toBeVisible();
});

test("UI-L2 email password failure is inline and the toggle shows the password", async ({ page }) => {
  await openLogin(page, "lgn-password-denied");
  await page.getByRole("button", { name: "邮箱", exact: true }).click();
  await page.getByRole("textbox", { name: "邮箱" }).fill("pikpak-test@example.invalid");
  await page.getByRole("textbox", { name: "密码" }).fill("invented-secret");
  const pw = page.getByRole("textbox", { name: "密码" });
  await expect(pw).toHaveAttribute("type", "password");
  await page.getByRole("button", { name: "显示密码" }).click();
  await expect(pw).toHaveAttribute("type", "text");
  await page.getByRole("button", { name: "隐藏密码" }).click();
  await expect(pw).toHaveAttribute("type", "password");
  await page.getByRole("button", { name: "登录" }).click();
  await expect(page.getByRole("alert")).toContainText("授权未获得批准");
});

test("UI-L1 QR page reaches waiting scan and logs in after confirmation", async ({ page }) => {
  await openLogin(page, "lgn-qr-success");
  await page.getByRole("button", { name: "扫码", exact: true }).click();
  await expect(page.getByText("等待手机确认")).toBeVisible();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
});

test("UI-L1 expired QR offers a refresh that starts a new attempt", async ({ page }) => {
  await openLogin(page, "lgn-qr-expired");
  await page.getByRole("button", { name: "扫码", exact: true }).click();
  await expect(page.locator(".mp-login-qr-svg svg")).toBeVisible();
  await expect(page.locator(".mp-login-qr-expired")).toBeVisible({ timeout: 8_000 });
  await page.getByRole("button", { name: "刷新二维码" }).click();
  await expect(page.locator(".mp-login-qr-expired")).toHaveCount(0);
  await expect(page.getByText("等待手机确认")).toBeVisible();
});

test("UI-L1 qr denied keeps qr and back returns to main", async ({ page }) => {
  await openLogin(page, "lgn-qr-denied");
  await page.getByRole("button", { name: "扫码", exact: true }).click();
  await expect(page.locator(".mp-login-qr-svg svg")).toBeVisible();
  // R12: the poll settles with access_denied while the ticket is still valid.
  await expect(page.getByRole("alert")).toContainText("授权未获得批准", { timeout: 8_000 });
  // The QR must stay rendered, dimmed under an overlay with the denial wording.
  await expect(page.locator(".mp-login-qr-svg svg")).toBeVisible();
  await expect(page.locator(".mp-login-qr-expired")).toContainText("授权未获得批准，请重新发起授权");
  await expect(page.getByRole("button", { name: "刷新二维码" })).toBeVisible();
  // The dead-back regression: 返回 must leave the QR page for the main page.
  await page.getByRole("button", { name: "返回" }).click();
  await expect(page.getByRole("button", { name: "使用 Google 登录" })).toBeVisible();
});

test("UI-L1 qr expired keeps qr with refresh", async ({ page }) => {
  await openLogin(page, "lgn-qr-expired");
  await page.getByRole("button", { name: "扫码", exact: true }).click();
  await expect(page.locator(".mp-login-qr-svg svg")).toBeVisible();
  // R12: ticket deadline expiry keeps the QR rendered with the expiry overlay.
  await expect(page.locator(".mp-login-qr-expired")).toContainText("二维码已过期，请刷新后重新扫码");
  await expect(page.getByRole("button", { name: "刷新二维码" })).toBeVisible();
  await page.getByRole("button", { name: "返回" }).click();
  await expect(page.getByRole("button", { name: "使用 Google 登录" })).toBeVisible();
});
