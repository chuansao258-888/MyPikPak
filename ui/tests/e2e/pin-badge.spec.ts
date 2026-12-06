import fs from "node:fs/promises";
import { expect, test, type Locator } from "@playwright/test";
import { open, signIn } from "./fe01-geometry-helpers";

const longName = "Long folder name that should be truncated ".repeat(4).trim();
const screenshotDir = "C:/Users/guany/AppData/Local/Temp/claude/s/391186380699/scratchpad";

async function expectInside(badge: Locator, container: Locator) {
  await expect(badge).toBeVisible();
  const a = await badge.boundingBox();
  const b = await container.boundingBox();
  expect(a).not.toBeNull();
  expect(b).not.toBeNull();
  expect(a!.x).toBeGreaterThanOrEqual(b!.x);
  expect(a!.y).toBeGreaterThanOrEqual(b!.y);
  expect(a!.x + a!.width).toBeLessThanOrEqual(b!.x + b!.width);
  expect(a!.y + a!.height).toBeLessThanOrEqual(b!.y + b!.height);
  expect(a!.width).toBeGreaterThan(0);
  expect(a!.height).toBeGreaterThan(0);
}

async function expectColumnGap(marker: Locator, row: Locator) {
  await expect.poll(async () => {
    const markerBox = await marker.boundingBox();
    const sizeBox = await row.locator(".mp-list-size").boundingBox();
    return markerBox && sizeBox ? sizeBox.x - (markerBox.x + markerBox.width) : 0;
  }).toBeGreaterThanOrEqual(8);
}

async function expectTopRightCapsule(badge: Locator, thumb: Locator, combined: boolean) {
  await expect(badge).toBeVisible();
  const badgeBox = await badge.boundingBox();
  const thumbBox = await thumb.boundingBox();
  expect(badgeBox).not.toBeNull();
  expect(thumbBox).not.toBeNull();
  expect(Math.abs(badgeBox!.x - (thumbBox!.x + thumbBox!.width - 8 - badgeBox!.width))).toBeLessThanOrEqual(1);
  expect(Math.abs(badgeBox!.y - (thumbBox!.y + 8))).toBeLessThanOrEqual(1);
  expect(Math.abs(badgeBox!.height - 24)).toBeLessThanOrEqual(1);
  expect(badgeBox!.width).toBeGreaterThanOrEqual(combined ? 41 : 23);
  expect(badgeBox!.width).toBeLessThanOrEqual(combined ? 43 : 25);
  expect(badgeBox!.x).toBeGreaterThan(thumbBox!.x + 8);
  if (combined) {
    const iconBoxes = await badge.locator("svg").evaluateAll((icons) => icons.map((icon) => {
      const rect = icon.getBoundingClientRect();
      return { x: rect.x, y: rect.y, width: rect.width, height: rect.height };
    }));
    expect(iconBoxes).toHaveLength(2);
    const centers = iconBoxes.map((box) => box.y + box.height / 2);
    expect(Math.abs(centers[0]! - centers[1]!)).toBeLessThanOrEqual(1);
  }
}

for (const width of [1440, 980]) {
  test(`long pinned folder badge remains visible at ${width}`, async ({ page }) => {
    await open(page, width, 900, "m5b");
    await signIn(page, 16);
    const folder = page.getByRole("option", { name: /旅行照片/ });
    await folder.click({ button: "right" });
    await page.getByRole("menuitem", { name: "重命名" }).click();
    const dialog = page.getByRole("dialog", { name: "重命名" });
    await dialog.getByRole("textbox").fill(longName);
    await dialog.getByRole("button", { name: "重命名" }).click();
    const entry = page.getByRole("option", { name: new RegExp("Long folder name") });
    await expect(entry).toBeVisible();
    await entry.click({ button: "right" });
    await page.getByRole("menuitem", { name: "固定", exact: true }).click();
    const badge = entry.getByRole("img", { name: "已固定", exact: true });
    await expectTopRightCapsule(badge, entry.locator(".mp-file-card-thumb"), false);
    if (width === 1440) {
      await fs.mkdir(screenshotDir, { recursive: true });
      await page.screenshot({ path: `${screenshotDir}/pin-grid.png` });
    }
    await entry.click({ button: "right" });
    await page.getByRole("menuitem", { name: "加星标" }).click();
    const combinedBadge = entry.getByRole("img", { name: "已固定，已加星标", exact: true });
    await expectTopRightCapsule(combinedBadge, entry.locator(".mp-file-card-thumb"), true);
    const shortEntry = page.getByRole("option", { name: /2026 夏季归档/ });
    await shortEntry.click({ button: "right" });
    await page.getByRole("menuitem", { name: "固定", exact: true }).click();
    await expectTopRightCapsule(shortEntry.getByRole("img", { name: "已固定", exact: true }), shortEntry.locator(".mp-file-card-thumb"), false);
    await page.getByRole("button", { name: "列表视图" }).click();
    const listPin = entry.getByRole("img", { name: "已固定", exact: true });
    await expectInside(listPin, entry);
    await expectColumnGap(listPin, entry);
    await expectColumnGap(entry.getByRole("img", { name: "已加星标" }), entry);
    await expectColumnGap(shortEntry.getByRole("img", { name: "已固定" }), shortEntry);
    await expect(entry.locator(".mp-file-row-name")).toHaveJSProperty("title", longName);
    const truncated = await entry.locator(".mp-file-row-name").evaluate((el) => el.scrollWidth > el.clientWidth);
    expect(truncated).toBe(true);
    if (width === 1440) await page.screenshot({ path: `${screenshotDir}/pin-list.png` });
  });
}
