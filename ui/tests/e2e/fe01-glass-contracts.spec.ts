import { expect, test, type Locator, type Page } from "@playwright/test";
import {
  elevatedGlass, open, settle, signIn,
} from "./fe01-geometry-helpers";

test.use({ locale: "zh-CN", timezoneId: "Asia/Singapore", deviceScaleFactor: 1 });

type InkContrast = { color: string; backgroundColor: string; ratio: number };

async function computedInkContrast(surface: Locator, text: Locator): Promise<InkContrast> {
  return text.evaluate((textElement, surfaceElement) => {
    const rgb = (value: string) => value.match(/[\d.]+/g)!.slice(0, 3).map(Number);
    const luminance = ([red, green, blue]: number[]) => {
      const linear = (channel: number) => {
        const srgb = channel / 255;
        return srgb <= 0.04045 ? srgb / 12.92 : ((srgb + 0.055) / 1.055) ** 2.4;
      };
      return 0.2126 * linear(red!) + 0.7152 * linear(green!) + 0.0722 * linear(blue!);
    };
    const color = getComputedStyle(textElement).color;
    const backgroundColor = getComputedStyle(surfaceElement as Element).backgroundColor;
    const foreground = luminance(rgb(color));
    const background = luminance(rgb(backgroundColor));
    return { color, backgroundColor, ratio: (Math.max(foreground, background) + 0.05) / (Math.min(foreground, background) + 0.05) };
  }, await surface.elementHandle());
}

async function setTransparencyFloor(page: Page, enabled: boolean) {
  await page.evaluate((floor) => {
    document.documentElement.style.setProperty("--glass-opacity", floor ? "0.5" : "1");
    // The M7b contract (and the golden capture) sets data-glass-thin="true"; a bare attribute does not match.
    if (floor) document.documentElement.setAttribute("data-glass-thin", "true");
    else document.documentElement.removeAttribute("data-glass-thin");
  }, enabled);
}

async function expectGlassElInk(page: Page, name: string, surface: Locator, text: Locator) {
  await expect(surface, `${name} surface`).toBeVisible();
  await expect(text, `${name} text`).toBeVisible();
  await setTransparencyFloor(page, false);
  const defaultInk = await computedInkContrast(surface, text);
  await setTransparencyFloor(page, true);
  const floorInk = await computedInkContrast(surface, text);
  expect(floorInk.color, `${name} preserves its computed ink at the floor`).toBe(defaultInk.color);
  expect(floorInk.backgroundColor, `${name} uses a computed surface fill`).toMatch(/^rgba?\(/);
  expect(floorInk.ratio, `${name} computed color/background contrast at floor 0.5`).toBeGreaterThanOrEqual(4.5);
}

// STI-04 (UI-R45): thin ink is scoped to five glass consumers; glass-el retains its own computed ink.
test("floor 0.5 switches only glass-tier ink and keeps each glass-el consumer readable", async ({ page }) => {
  test.setTimeout(90_000);
  await open(page, 1440, 900, "m5b");
  const loginCard = page.locator(".mp-login-card");
  await expectGlassElInk(page, "login card", loginCard, loginCard.locator(".mp-login-subtitle"));

  await signIn(page, 16);
  await page.getByRole("option").first().click();
  const bubble = page.locator(".mp-bubble-ball");
  await bubble.hover();
  const bubblePanel = page.locator(".mp-bubble-panel");
  await expect(bubblePanel).toBeVisible();

  await setTransparencyFloor(page, true);
  const primaryInk = await page.locator("html").evaluate((element) => getComputedStyle(element).getPropertyValue("--color-ink-primary").trim());
  for (const [name, surface] of [
    ["sidebar", page.locator(".mp-sidebar")],
    ["toolbar", page.locator(".mp-toolbar")],
    ["selection bar", page.locator('.mp-selection-bar[data-open="true"]')],
    ["floating ball", bubble],
    ["expanded bubble", bubblePanel],
  ] as const) {
    await expect(surface, name).toBeVisible();
    const ink = await surface.evaluate((element) => getComputedStyle(element).getPropertyValue("--color-ink-secondary").trim());
    expect(ink, `${name} switches its secondary ink at floor 0.5`).toBe(primaryInk);
  }

  // UI-R45 puts the expanded bubble card in the glass tier (its ink switches above); only its floor contrast is checked here.
  const bubbleInk = await computedInkContrast(bubblePanel, bubblePanel.locator(".mp-bubble-metrics small"));
  expect(bubbleInk.color, "expanded bubble uses the switched primary ink").toBe("rgb(32, 33, 36)");
  expect(bubbleInk.ratio, "expanded bubble contrast at floor 0.5").toBeGreaterThanOrEqual(4.5);
  await page.getByRole("option").first().click({ button: "right" });
  const menu = page.getByRole("menu");
  await expectGlassElInk(page, "drive menu", menu, menu.getByRole("menuitem").first());
  await page.keyboard.press("Escape");

  // Logout has no dialog without active local transfers (§2.8), so use the shared new-folder dialog.
  await page.getByRole("button", { name: "新建文件夹", exact: true }).click();
  const sharedDialog = page.locator(".mp-dialog-panel.mp-glass");
  await expectGlassElInk(page, "shared dialog", sharedDialog, sharedDialog.locator("label").first());
  await sharedDialog.getByRole("button", { name: "取消", exact: true }).click();
  await expect(sharedDialog).toBeHidden();

  await page.getByRole("option").first().click();
  await page.getByRole("button", { name: "下载到 PC" }).click();
  const nativeDialog = page.locator("dialog.mp-dialog.mp-download-dialog");
  await expectGlassElInk(page, "native dialog", nativeDialog, nativeDialog.locator(".mp-download-caption"));
});

// STI-11 (§2.4): shared dialog surfaces match their tier triplet.
test("shared dialog surfaces match their §2.4 tier triplet", async ({ page }) => {
  await open(page, 1440, 900, "normal");
  await signIn(page);
  await settle(page);
  await page.getByRole("option").first().click();
  await page.getByRole("button", { name: "详细信息" }).click();
  const detail = page.locator("[data-dialog='file-detail']");
  await expect(detail).toBeVisible({ timeout: 5000 });
  const detailStyle = await detail.evaluate((el) => {
    const s = getComputedStyle(el);
    return { bg: s.backgroundColor, bf: s.backdropFilter, border: s.borderTopColor, bw: s.borderTopWidth };
  });
  expect(detailStyle.bg).toBe(elevatedGlass.backgroundColor);
  expect(detailStyle.bf).toBe(elevatedGlass.backdropFilter);
  expect(detailStyle.border).toBe(elevatedGlass.borderTopColor);
  expect(detailStyle.bw).toBe("1px");
  await page.keyboard.press("Escape");
  await expect(detail).toHaveCount(0);
  await settle(page);

  await page.getByRole("option").first().click();
  await page.getByRole("button", { name: "下载到 PC" }).click();
  const dlDialog = page.locator("dialog.mp-dialog.mp-download-dialog");
  await expect(dlDialog).toBeVisible({ timeout: 5000 });
  const dlStyle = await dlDialog.evaluate((el) => {
    const s = getComputedStyle(el);
    return { bg: s.backgroundColor, bf: s.backdropFilter, border: s.borderTopColor, bw: s.borderTopWidth };
  });
  expect(dlStyle.bg).toBe(elevatedGlass.backgroundColor);
  expect(dlStyle.bf).toBe(elevatedGlass.backdropFilter);
  expect(dlStyle.border).toBe(elevatedGlass.borderTopColor);
  expect(dlStyle.bw).toBe("1px");
  await page.keyboard.press("Escape");

  // TransferDeleteDialog and DownloadConfirmDialog share the common modal shell.
  await open(page, 1440, 900, "transfer-mixed");
  await signIn(page, 16);
  await page.getByRole("button", { name: "传输", exact: true }).click();
  await page.getByRole("button", { name: "更多操作 拍摄清单.pdf" }).click();
  await page.getByRole("menuitem", { name: "删除", exact: true }).click();
  const transferDelete = page.locator("dialog.mp-dialog.mp-delete-dialog");
  await expect(transferDelete).toBeVisible({ timeout: 5000 });
  const transferDeleteStyle = await transferDelete.evaluate((el) => {
    const s = getComputedStyle(el);
    return { bg: s.backgroundColor, bf: s.backdropFilter, border: s.borderTopColor, bw: s.borderTopWidth };
  });
  expect(transferDeleteStyle.bg).toBe(elevatedGlass.backgroundColor);
  expect(transferDeleteStyle.bf).toBe(elevatedGlass.backdropFilter);
  expect(transferDeleteStyle.border).toBe(elevatedGlass.borderTopColor);
  expect(transferDeleteStyle.bw).toBe("1px");
});


