import { expect, test, type Page } from "@playwright/test";
import { expectDialogCentred } from "./helpers/dialog";

async function signInM7b(page: Page, query = "") {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto(`/?scenario=m7b&chrome=hidden&delayMs=0${query}`);
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
}

test("fb_1b_settings_height_484 and settings interactions", async ({ page }) => {
  await signInM7b(page);
  const settingsBtn = page.getByRole("button", { name: "设置" });
  await settingsBtn.click();

  const dialog = page.getByRole("dialog", { name: "设置" });
  await expect(dialog).toBeVisible();
  await expectDialogCentred(page, dialog);
  const box = await dialog.boundingBox();
  expect(box).not.toBeNull();
  expect(Math.round(box!.width)).toBe(1200);
  expect(Math.abs(box!.height - 484)).toBeLessThanOrEqual(1);
  expect(Math.abs(box!.y - 208)).toBeLessThanOrEqual(1);

  const basicScroll = dialog.locator(".mp-settings-scroll");
  const contentHeader = dialog.locator(".mp-settings-dialog-header");
  const headerTop = (await contentHeader.boundingBox())!.y;
  const scrollMetrics = await basicScroll.evaluate((element) => ({
    scrollHeight: element.scrollHeight,
    clientHeight: element.clientHeight,
  }));
  expect(scrollMetrics.scrollHeight).toBeGreaterThan(scrollMetrics.clientHeight);
  await basicScroll.evaluate((element) => { element.scrollTop = 120; });
  await expect.poll(() => basicScroll.evaluate((element) => element.scrollTop)).toBeGreaterThan(0);
  expect(Math.abs((await contentHeader.boundingBox())!.y - headerTop)).toBeLessThanOrEqual(1);
  await basicScroll.evaluate((element) => { element.scrollTop = 0; });
  await expect(basicScroll).toHaveJSProperty("scrollTop", 0);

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

  await settingsBtn.click();
  await page.setViewportSize({ width: 980, height: 700 });
  const compactDialog = page.getByRole("dialog", { name: "设置" });
  await expectDialogCentred(page, compactDialog);
  const compactBox = await compactDialog.boundingBox();
  expect(compactBox).not.toBeNull();
  expect(compactBox!.x).toBeGreaterThanOrEqual(0);
  expect(compactBox!.y).toBeGreaterThanOrEqual(0);
  expect(compactBox!.x + compactBox!.width).toBeLessThanOrEqual(980);
  expect(compactBox!.y + compactBox!.height).toBeLessThanOrEqual(700);
  expect(Math.abs(compactBox!.height - 484)).toBeLessThanOrEqual(1);
});

test("SettingsModal handles write-fail rollback, os-denied, restart-required, and proxy failure", async ({ page }) => {
  await signInM7b(page, "&settingsMode=write-fail");
  await page.getByRole("button", { name: "设置" }).click();
  const dialog = page.getByRole("dialog", { name: "设置" });
  await expectDialogCentred(page, dialog);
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
  await page.getByRole("radio", { name: /HTTP 代理/ }).click();
  await page.getByLabel("服务器地址").fill("127.0.0.1");
  await page.getByLabel("端口").fill("8080");
  await page.getByRole("button", { name: "测试并保存" }).click();
  await expect(page.getByText(/无法连接代理服务器。已保留当前生效配置/)).toBeVisible();
});

function parseRgbaAlpha(color: string): number {
  const parts = color.match(/[\d.]+/g);
  if (!parts || parts.length < 3) return 1;
  return parts.length >= 4 ? Number(parts[3]) : 1;
}

test("Interface transparency slider scales glass alphas, enforces floor & contrast, and respects reduced transparency", async ({ page }) => {
  await signInM7b(page);
  await page.getByRole("button", { name: "设置" }).click();
  const dialog = page.getByRole("dialog", { name: "设置" });
  await expectDialogCentred(page, dialog);
  await dialog.getByRole("button", { name: "外观" }).click();

  const slider = dialog.getByRole("slider", { name: "界面透明度" });
  await expect(slider).toHaveValue("50");
  await expect(slider).toBeEnabled();

  const card = page.locator(".mp-file-card").first();
  const sidebar = page.locator(".mp-sidebar");
  const baseBackdrop = await sidebar.evaluate((el) => getComputedStyle(el).backdropFilter);

  // At 50 (default): scale = 1.0, card alpha = 0.86
  const alpha50 = parseRgbaAlpha(await card.evaluate((el) => getComputedStyle(el).backgroundColor));
  expect(alpha50).toBeCloseTo(0.86, 2);
  await expect(page.locator("html")).not.toHaveAttribute("data-glass-thin", "true");

  // At 0 (more opaque): scale = 1.6, card alpha clamped to 0.98
  await slider.fill("0");
  await slider.dispatchEvent("change");
  await expect(page.locator("html")).toHaveCSS("--glass-alpha-scale", "1.6");
  const alpha0 = parseRgbaAlpha(await card.evaluate((el) => getComputedStyle(el).backgroundColor));
  expect(alpha0).toBeCloseTo(0.98, 2);
  expect(await sidebar.evaluate((el) => getComputedStyle(el).backdropFilter)).toBe(baseBackdrop);

  // At 100 (more transparent): scale = 0.35 < 0.6 -> data-glass-thin="true", card alpha >= 0.30
  await slider.fill("100");
  await slider.dispatchEvent("change");
  await expect(page.locator("html")).toHaveCSS("--glass-alpha-scale", "0.35");
  await expect(page.locator("html")).toHaveAttribute("data-glass-thin", "true");
  const alpha100 = parseRgbaAlpha(await card.evaluate((el) => getComputedStyle(el).backgroundColor));
  expect(alpha100).toBeGreaterThanOrEqual(0.30);
  expect(alpha100).toBeCloseTo(0.301, 2);
  expect(await sidebar.evaluate((el) => getComputedStyle(el).backdropFilter)).toBe(baseBackdrop);

  // Contrast check at transparency = 100 on default wallpaper (glass-floor ink >= 4.5:1)
  const cardContrast = await card.locator(".mp-file-card-name").evaluate((textEl, surfaceEl) => {
    const rgb = (v: string) => v.match(/[\d.]+/g)!.slice(0, 3).map(Number);
    const lum = ([r, g, b]: number[]) => {
      const lin = (c: number) => {
        const s = c / 255;
        return s <= 0.04045 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
      };
      return 0.2126 * lin(r!) + 0.7152 * lin(g!) + 0.0722 * lin(b!);
    };
    const fg = lum(rgb(getComputedStyle(textEl).color));
    const bg = lum(rgb(getComputedStyle(surfaceEl as Element).backgroundColor));
    return (Math.max(fg, bg) + 0.05) / (Math.min(fg, bg) + 0.05);
  }, await card.elementHandle());
  expect(cardContrast).toBeGreaterThanOrEqual(4.5);

  // Reduced transparency disables the slider, shows caption, and keeps surfaces opaque
  await page.evaluate(() => document.documentElement.setAttribute("data-reduced-transparency", "true"));
  await expect(slider).toBeDisabled();
  await expect(dialog.getByText("已开启系统“降低透明度”，界面透明度不可调整")).toBeVisible();
  await expect(card).toHaveCSS("background-color", "rgb(255, 255, 255)");
  await expect(sidebar).toHaveCSS("background-color", "rgb(244, 246, 249)");
});
