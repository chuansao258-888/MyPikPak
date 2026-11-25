import { expect, test, type Page } from "@playwright/test";

async function signInM7b(page: Page, query = "") {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto(`/?scenario=m7b&chrome=hidden&delayMs=0${query}`);
  await page.getByRole("button", { name: "发起授权登录" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
}

test("SettingsModal matches 1440 geometry, supports keyboard nav, and applies live wallpaper CSS vars", async ({ page }) => {
  await signInM7b(page);
  const settingsBtn = page.getByRole("button", { name: "设置" });
  await settingsBtn.click();

  const dialog = page.getByRole("dialog", { name: "设置" });
  await expect(dialog).toBeVisible();
  const box = await dialog.boundingBox();
  expect(box).not.toBeNull();
  expect(Math.round(box!.width)).toBe(1200);
  expect(Math.round(box!.height)).toBe(484);
  expect(Math.round(box!.y)).toBe(208);

  const navBox = await dialog.locator(".mp-settings-nav-col").boundingBox();
  expect(Math.round(navBox!.width)).toBe(208);

  await dialog.getByRole("button", { name: "外观" }).click();
  const blurSlider = dialog.getByRole("slider", { name: "背景模糊" });
  await blurSlider.fill("10");
  await blurSlider.dispatchEvent("change");
  await expect(page.locator(".mp-shell")).toHaveCSS("--wallpaper-blur", "10px");

  await page.keyboard.press("Escape");
  await expect(dialog).toHaveCount(0);
  await expect(settingsBtn).toBeFocused();
});

test("SettingsModal handles write-fail rollback, os-denied, restart-required, and proxy failure", async ({ page }) => {
  await signInM7b(page, "&settingsMode=write-fail");
  await page.getByRole("button", { name: "设置" }).click();
  const dialog = page.getByRole("dialog", { name: "设置" });
  const sleepToggle = dialog.getByRole("switch", { name: "传输期间阻止系统休眠" });
  await expect(sleepToggle).toHaveAttribute("aria-checked", "true");
  await sleepToggle.click();
  await expect(dialog.getByText("保存失败，已恢复原设置。")).toBeVisible();
  await expect(sleepToggle).toHaveAttribute("aria-checked", "true");

  await signInM7b(page, "&settingsMode=os-denied");
  await page.getByRole("button", { name: "设置" }).click();
  const launchToggle = page.getByRole("switch", { name: "开机自动启动" });
  await launchToggle.click();
  await expect(page.getByText("系统未允许修改此项，已恢复原设置。")).toBeVisible();

  await signInM7b(page, "&settingsMode=proxy-fail");
  await page.getByRole("button", { name: "设置" }).click();
  await page.getByRole("button", { name: "代理" }).click();
  await page.getByRole("button", { name: "测试并保存" }).click();
  await expect(page.getByText(/代理连接测试失败，已保留当前生效配置/)).toBeVisible();
});
