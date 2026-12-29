import { expect, test, type Locator, type Page } from "@playwright/test";
import { open, signIn } from "./fe01-geometry-helpers";

const VIEWPORTS = [
  { width: 1440, height: 900 },
  { width: 980, height: 720 },
] as const;

const navTo = (page: Page, name: RegExp) =>
  page.getByRole("navigation", { name: "主导航" }).getByRole("button", { name });

async function scrollIntoPage(scroll: Locator): Promise<number> {
  await expect.poll(() => scroll.evaluate((node) => node.scrollHeight - node.clientHeight)).toBeGreaterThan(40);
  const top = await scroll.evaluate((node) => {
    const max = node.scrollHeight - node.clientHeight;
    node.scrollTop = Math.max(1, Math.min(280, Math.floor(max * 0.6)));
    node.dispatchEvent(new Event("scroll"));
    return node.scrollTop;
  });
  expect(top).toBeGreaterThan(0);
  return top;
}

async function visitTransfersAndReturn(page: Page, title: string): Promise<number> {
  const scroll = page.locator(".mp-content-scroll");
  const top = await scrollIntoPage(scroll);
  await navTo(page, /^传输/).click();
  await expect(page.getByRole("heading", { name: "传输", exact: true })).toBeVisible();
  await navTo(page, /^全部文件/).click();
  await expect(page.getByRole("heading", { name: title, exact: true })).toBeVisible();
  await expect.poll(() => scroll.evaluate((node) => node.scrollTop)).toBe(top);
  return top;
}

for (const { width, height } of VIEWPORTS) {
  test(`LC-107 root keeps its place at ${width}x${height}`, async ({ page }) => {
    await open(page, width, height, "m7b");
    await signIn(page, 16);
    await visitTransfersAndReturn(page, "全部文件");
  });

  test(`LC-107 旅行照片 keeps its place at ${width} with a short viewport`, async ({ page }) => {
    await open(page, width, height, "m7b");
    await signIn(page, 16);
    await page.getByRole("option", { name: /旅行照片/ }).first().dblclick();
    await expect(page.getByRole("heading", { name: "旅行照片", exact: true })).toBeVisible();
    await page.setViewportSize({ width, height: 360 });
    await visitTransfersAndReturn(page, "旅行照片");
  });
}
