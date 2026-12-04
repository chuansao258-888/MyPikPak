import { expect, test, type Locator, type Page } from "@playwright/test";
import { openM4, trashNav } from "./m4-helpers";

async function signIn(page: Page, scenario = "m7a") {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto(`/?scenario=${scenario}&chrome=hidden&delayMs=0`);
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
}

async function clickMask(page: Page, panel: Locator) {
  const box = await panel.boundingBox();
  expect(box).not.toBeNull();
  await page.mouse.click(Math.max(8, box!.x - 8), Math.max(8, box!.y - 8));
}

test("UI-R54 shared dialogs distinguish clean, interrupted, and dirty mask dismissal", async ({ page }) => {
  await signIn(page);
  const trigger = page.getByRole("button", { name: "新建文件夹", exact: true });
  await trigger.click();
  const dialog = page.getByRole("dialog", { name: "新建文件夹" });
  await expect(dialog).toBeVisible();
  await clickMask(page, dialog);
  await expect(dialog).toHaveCount(0);
  await expect(trigger).toBeFocused();

  await trigger.click();
  await expect(dialog).toBeVisible();
  const dialogBox = await dialog.boundingBox();
  expect(dialogBox).not.toBeNull();
  await page.mouse.move(dialogBox!.x + 12, dialogBox!.y + 12);
  await page.mouse.down();
  await page.mouse.move(Math.max(8, dialogBox!.x - 8), Math.max(8, dialogBox!.y - 8));
  await page.mouse.up();
  await expect(dialog).toBeVisible();

  await dialog.getByRole("textbox").fill("R54");
  await clickMask(page, dialog);
  await expect(dialog).toBeVisible();
  expect(await dialog.evaluate((node) => node.getAnimations().some((animation) => animation.playState === "running" || animation.playState === "finished"))).toBe(true);
  await page.keyboard.press("Escape");
  await expect(dialog).toHaveCount(0);
});

test("UI-R54 destructive confirmation treats a mask click as cancel", async ({ page }) => {
  await openM4(page);
  await trashNav(page).click();
  const items = page.getByRole("option");
  await expect(items.first()).toBeVisible();
  const count = await items.count();
  expect(count).toBeGreaterThan(0);
  await page.getByRole("button", { name: "清空回收站", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "清空回收站" });
  await expect(dialog).toBeVisible();
  await clickMask(page, dialog);
  await expect(dialog).toHaveCount(0);
  await expect(items).toHaveCount(count);
});

test("UI-R54 native details closes when its backdrop is clicked", async ({ page }) => {
  await signIn(page);
  await page.getByRole("option").first().click();
  await page.getByRole("button", { name: "详细信息" }).click();
  const dialog = page.locator("dialog[data-dialog='file-detail']");
  await expect(dialog).toBeVisible();
  const box = await dialog.boundingBox();
  expect(box).not.toBeNull();
  await page.mouse.click(Math.max(8, box!.x - 8), Math.max(8, box!.y - 8));
  await expect(dialog).toHaveCount(0);
});

test("UI-R54 every open context menu has only between-group separators", async ({ page }) => {
  await signIn(page);
  await page.getByRole("option").first().click({ button: "right" });
  const menu = page.getByRole("menu", { name: "条目操作" });
  await expect(menu).toBeVisible();
  const valid = await page.locator("[role=menu]").evaluateAll((menus) => menus.every((menu) => {
    const children = Array.from(menu.children);
    const separators = children.map((child, index) => child.getAttribute("role") === "separator" ? index : -1).filter((index) => index >= 0);
    return separators.every((index) => index > 0 && index < children.length - 1
      && children[index - 1]?.getAttribute("role") !== "separator"
      && children[index + 1]?.getAttribute("role") !== "separator");
  }));
  expect(valid).toBe(true);
});
