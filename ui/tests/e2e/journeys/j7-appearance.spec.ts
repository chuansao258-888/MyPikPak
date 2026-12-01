import { expect, test } from "@playwright/test";

const VIEWPORTS = [
  { width: 1440, height: 900 },
  { width: 980, height: 700 },
] as const;

function parseRgbaAlpha(color: string): number {
  const parts = color.match(/[\d.]+/g);
  if (!parts || parts.length < 3) return 1;
  return parts.length >= 4 ? Number(parts[3]) : 1;
}

for (const vp of VIEWPORTS) {
  test(`UI-R59-G1, UI-R59-G2: transparency 0/50/100 changes alpha with >=4.5:1 contrast, rt disables slider, shell radii share token (${vp.width}x${vp.height})`, async ({ page }) => {
    await page.setViewportSize(vp);
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/?scenario=m7b&chrome=hidden&delayMs=0");

    await page.getByRole("button", { name: "使用 Google 登录" }).click();
    await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();

    // UI-R59-G1: sidebar and toolbar share --radius-shell, sidebar top-right corner is 0.
    const sidebar = page.locator(".mp-sidebar");
    const toolbar = page.locator(".mp-toolbar");
    const radii = await Promise.all([
      sidebar.evaluate((el) => getComputedStyle(el).borderTopRightRadius),
      sidebar.evaluate((el) => getComputedStyle(el).borderBottomRightRadius),
      toolbar.evaluate((el) => getComputedStyle(el).borderBottomLeftRadius),
      toolbar.evaluate((el) => getComputedStyle(el).borderBottomRightRadius),
    ]);
    expect(radii[0]).toBe("0px");
    expect(radii[1]).toBe(radii[2]);
    expect(radii[1]).toBe(radii[3]);
    expect(parseFloat(radii[1])).toBeGreaterThan(0);

    // UI-R59-G2: transparency slider at 0 / 50 / 100 (settings gear is visible on desktop > 1120px).
    const card = page.locator(".mp-file-card").first();
    const settingsBtn = page.getByRole("button", { name: "设置" });
    if (await settingsBtn.isVisible()) {
      await settingsBtn.click();
      const dialog = page.getByRole("dialog", { name: "设置" });
      await dialog.getByRole("button", { name: "外观" }).click();

      const slider = dialog.getByRole("slider", { name: "界面透明度" });
      await expect(slider).toHaveValue("50");
      await expect(slider).toBeEnabled();

      const alpha50 = parseRgbaAlpha(await card.evaluate((el) => getComputedStyle(el).backgroundColor));
      expect(alpha50).toBeCloseTo(0.86, 2);

      await slider.fill("0");
      await slider.dispatchEvent("change");
      const alpha0 = parseRgbaAlpha(await card.evaluate((el) => getComputedStyle(el).backgroundColor));
      expect(alpha0).toBeCloseTo(0.98, 2);

      await slider.fill("100");
      await slider.dispatchEvent("change");
      const alpha100 = parseRgbaAlpha(await card.evaluate((el) => getComputedStyle(el).backgroundColor));
      expect(alpha100).toBeGreaterThanOrEqual(0.30);
      expect(alpha100).toBeLessThan(alpha50);
    }

    // Contrast >= 4.5:1 on default wallpaper.
    const contrast = await card.locator(".mp-file-card-name").evaluate((textEl, surfaceEl) => {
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
    expect(contrast).toBeGreaterThanOrEqual(4.5);

    // Reduced transparency disables the slider and keeps surfaces opaque.
    await page.goto("/?scenario=m7b&chrome=hidden&delayMs=0&rt=1");
    await page.getByRole("button", { name: "使用 Google 登录" }).click();
    if (await settingsBtn.isVisible()) {
      await settingsBtn.click();
      await page.getByRole("dialog", { name: "设置" }).getByRole("button", { name: "外观" }).click();
      await expect(page.getByRole("dialog", { name: "设置" }).getByRole("slider", { name: "界面透明度" })).toBeDisabled();
    }
    const rtAlpha = parseRgbaAlpha(await page.locator(".mp-file-card").first().evaluate((el) => getComputedStyle(el).backgroundColor));
    expect(rtAlpha).toBeGreaterThanOrEqual(0.95);
  });
}
