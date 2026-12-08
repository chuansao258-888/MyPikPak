import { expect, test, type Locator, type Page } from "@playwright/test";

async function signIn(page: Page) {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("/?scenario=m5b&chrome=hidden&delayMs=0");
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
}

async function expectBoxNear(target: Locator, expected: { x: number; y: number; width: number; height: number }) {
  const box = (await target.boundingBox())!;
  expect(Math.abs(box.x - expected.x)).toBeLessThanOrEqual(2);
  expect(Math.abs(box.y - expected.y)).toBeLessThanOrEqual(2);
  expect(Math.abs(box.width - expected.width)).toBeLessThanOrEqual(2);
  expect(Math.abs(box.height - expected.height)).toBeLessThanOrEqual(2);
}

test("bubble 334 geometry, keyboard move, drag clamp, 980x700 re-clamp and free position across SelectionBar", async ({ page }) => {
  await signIn(page);
  const bubble = page.getByRole("button", { name: "云下载，2 个活动任务", exact: true });
  await expect(bubble).toBeVisible();
  const anchor = page.locator(".mp-bubble-anchor");
  await expectBoxNear(anchor, { x: 1340, y: 816, width: 72, height: 72 });
  await expect(anchor).toHaveCSS("right", "28px");
  await expect(anchor).toHaveCSS("bottom", "12px");
  await expectBoxNear(bubble, { x: 1348, y: 824, width: 56, height: 56 });

  await bubble.hover();
  const panel = page.getByRole("region", { name: "传输摘要" });
  await expect(panel).toBeVisible();
  await expectBoxNear(panel, { x: 1028, y: 533.3, width: 376, height: 266.4 });

  await bubble.focus();
  await expect(panel).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(panel).toHaveCount(0);
  await page.keyboard.press("ArrowLeft");
  await expect(bubble).toHaveAttribute("data-ball-x", "1332");
  await page.keyboard.press("ArrowRight");
  await expect(bubble).toHaveAttribute("data-ball-x", "1348");
  await page.keyboard.press("Shift+ArrowUp");
  await expect.poll(async () => Math.round((await bubble.boundingBox())!.y)).toBe(776);
  await page.keyboard.press("Shift+ArrowDown");
  await expect.poll(async () => Math.round((await bubble.boundingBox())!.y)).toBe(824);

  const start = (await bubble.boundingBox())!;
  await page.mouse.move(start.x + start.width / 2, start.y + start.height / 2);
  await page.mouse.down();
  await page.mouse.move(start.x + start.width / 2 + 40, start.y + start.height / 2, { steps: 5 });
  await page.mouse.up();
  await expect(bubble).toHaveAttribute("data-ball-x", "1376");
  await expect(anchor).toHaveCSS("right", "0px");
  await expect(panel).toHaveCount(0);

  await page.setViewportSize({ width: 980, height: 700 });
  await expect(bubble).toHaveAttribute("data-ball-x", "916");
  await expectBoxNear(bubble, { x: 916, y: 624, width: 56, height: 56 });

  await page.getByRole("option").filter({ hasText: "海边日记.mp4" }).click();
  const bar = page.locator('.mp-selection-bar[data-open="true"]');
  await expect(bar).toBeVisible();
  // Opening the selection bar must not reset or push the bubble away from its current position.
  await expectBoxNear(bubble, { x: 916, y: 624, width: 56, height: 56 });

  // Drag freely below the selection bar while it is open, then re-select and confirm no reset.
  const barBox = (await bar.boundingBox())!;
  const beforeDrag = (await bubble.boundingBox())!;
  await page.mouse.move(beforeDrag.x + beforeDrag.width / 2, beforeDrag.y + beforeDrag.height / 2);
  await page.mouse.down();
  await page.mouse.move(barBox.x + barBox.width / 2, 664, { steps: 5 });
  await page.mouse.up();
  const dragged = (await bubble.boundingBox())!;
  expect(dragged.y).toBeGreaterThan(barBox.y);

  await page.getByRole("option").filter({ hasText: "海边日记.mp4" }).click({ modifiers: ["Control"] });
  await expect(bar).toHaveCount(0);
  await page.getByRole("option").filter({ hasText: "海边日记.mp4" }).click();
  await expect(bar).toBeVisible();
  await expectBoxNear(bubble, dragged);
});
