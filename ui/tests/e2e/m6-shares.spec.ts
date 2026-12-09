import { expect, test } from "@playwright/test";
import { chooseExpiration, openM6, sharesNav } from "./m6-helpers";
import { expectDialogCentred } from "./helpers/dialog";

test("fb_1a_no_item_count_under_titles; list, details edit and renewed revoke confirmation", async ({ page }) => {
  await openM6(page, "reconfirm");
  await sharesNav(page).click();
  await expect(page.locator(".mp-page-meta")).toHaveCount(0);
  const table = page.getByRole("table", { name: "分享列表" });
  await expect(table.getByRole("row")).toHaveCount(6);
  await expect(table.getByText("已撤销", { exact: true })).toBeVisible();
  await page.getByRole("button", { name: "已过期 2" }).click();
  await expect(table.getByRole("row")).toHaveCount(3);
  await page.getByRole("button", { name: "全部 5" }).click();
  const name = table.getByRole("row").filter({ hasText: "海边日记.mp4" })
    .getByRole("button", { name: /^海边日记/ });
  await name.click();
  await expect(name).toHaveAttribute("aria-pressed", "true");
  await name.click();
  const detail = page.getByRole("dialog", { name: "分享详情" });
  await expectDialogCentred(page, detail);
  await chooseExpiration(page, detail, "14天");
  await detail.getByRole("button", { name: "保存有效期" }).click();
  await expect(detail.getByRole("combobox", { name: "有效期" })).toHaveText("14 天");
  await expect(detail.getByText("已更新有效期")).toBeVisible();
  await detail.getByRole("button", { name: "取消分享" }).click();
  const confirm = page.getByRole("dialog", { name: "撤销这个分享？" });
  await expectDialogCentred(page, confirm);
  await expect(confirm.getByText("撤销后原链接失效；源文件不受影响。")).toBeVisible();
  await confirm.getByRole("button", { name: "确认撤销" }).click();
  await expect(confirm.getByText("撤销确认已失效，请重新确认。")).toBeVisible();
  await confirm.getByRole("button", { name: "重新确认" }).click();
  await confirm.getByRole("button", { name: "确认撤销" }).click();
  await expect(page.getByText("已撤销分享")).toBeVisible();
  await expect(name).toHaveCount(0);
  await expect(page.getByRole("button", { name: "全部 4" })).toBeVisible();
  await expect(page.getByText("来自分享的文件")).toHaveCount(0);
});

test("append errors use explicit retry and retain first-page rows", async ({ page }) => {
  await openM6(page, "append-error");
  await sharesNav(page).click();
  await expect(page.getByRole("row")).toHaveCount(3);
  await page.getByRole("button", { name: "重试加载更多" }).click();
  await expect(page.getByRole("row")).toHaveCount(6);
});

test("UX-01: navigation indicator stays over the active item after resizing from 1440 to 980", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await openM6(page);
  const shares = sharesNav(page);
  await shares.click();
  const nav = page.locator("nav.mp-nav-list");
  await page.setViewportSize({ width: 980, height: 700 });
  const active = nav.locator('[aria-current="page"]');
  const plate = nav.locator(".mp-nav-indicator");
  await expect.poll(async () => active.evaluate((item) => {
    const indicator = item.closest("nav.mp-nav-list")?.querySelector<HTMLElement>(".mp-nav-indicator");
    if (!indicator) return false;
    const itemBox = item.getBoundingClientRect();
    const plateBox = indicator.getBoundingClientRect();
    return plateBox.top < itemBox.bottom && plateBox.bottom > itemBox.top
      && plateBox.left < itemBox.right && plateBox.right > itemBox.left;
  })).toBe(true);
  await expect(plate).toBeVisible();
});
