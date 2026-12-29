import { expect, test } from "@playwright/test";
import { openM4 } from "./m4-helpers";

test("LC-112 menu entry on a picture, none on a folder, shell wallpaper changes", async ({ page }) => {
  await openM4(page, "m7b");

  const wallpaperImg = page.locator("img.mp-wallpaper-img");
  await expect(wallpaperImg).toBeAttached();
  const initialSrc = await wallpaperImg.getAttribute("src");

  const folder = page.locator('[role="option"][data-entry-id="fixture-folder-travel"]');
  await expect(folder).toBeVisible();
  await folder.click({ button: "right" });
  const folderMenu = page.getByRole("menu", { name: "条目操作" });
  await expect(folderMenu).toBeVisible();
  await expect(folderMenu.getByRole("menuitem", { name: "作为壁纸" })).toHaveCount(0);
  await page.keyboard.press("Escape");
  await expect(folderMenu).toHaveCount(0);

  await folder.dblclick();
  const image = page.locator('[role="option"][data-entry-id="travel-img-1"]');
  await expect(image).toBeVisible();
  await image.click({ button: "right" });
  const imageMenu = page.getByRole("menu", { name: "条目操作" });
  await expect(imageMenu).toBeVisible();
  const setWallpaper = imageMenu.getByRole("menuitem", { name: "作为壁纸" });
  await expect(setWallpaper).toBeVisible();
  await setWallpaper.click();

  await expect(page.getByText("已设为壁纸")).toBeVisible();
  await expect.poll(() => wallpaperImg.getAttribute("src")).not.toBe(initialSrc);
});
