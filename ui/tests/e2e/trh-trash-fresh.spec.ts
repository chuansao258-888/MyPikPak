import { expect, test } from "@playwright/test";
import { openM4, trashNav } from "./m4-helpers";

test("fb_1a_no_item_count_under_titles: entering trash refreshes after a move; 清空 works", async ({ page }) => {
  await openM4(page, "m4-writes");

  // 1. Open Trash while untouched and confirm the title has no item count.
  await trashNav(page).click();
  await expect(page.getByRole("option", { name: /海边日记/ })).toBeVisible();
  await expect(page.locator(".mp-page-meta")).toHaveCount(0);

  // 2. Go to Files and move one item to trash.
  await page.getByRole("navigation").getByRole("button", { name: "全部文件" }).click();
  const moved = page.getByRole("option", { name: /旅行照片/ });
  await moved.click();
  await moved.press("Delete");
  await expect(moved).toHaveCount(0, { timeout: 1000 });
  await expect(page.getByText("已移到回收站 1 项")).toBeVisible();

  // 3. Open Trash: without pressing refresh, the item is listed, the header
  // item list followed the move, and 清空回收站 is enabled.
  await trashNav(page).click();
  await expect(page.getByRole("option", { name: /旅行照片/ })).toBeVisible();
  await expect(page.locator(".mp-page-meta")).toHaveCount(0);
  const emptyButton = page.getByRole("button", { name: "清空回收站", exact: true });
  await expect(emptyButton).toBeEnabled();

  // 4. Click it, confirm, and the trash settles in its empty state.
  await emptyButton.click();
  const dialog = page.getByRole("dialog", { name: "清空回收站" });
  await dialog.getByRole("button", { name: "清空回收站", exact: true }).click();
  await expect(page.getByRole("heading", { name: "回收站为空" })).toBeVisible();
});
