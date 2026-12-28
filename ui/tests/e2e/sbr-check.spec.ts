import { expect, test, type Page } from "@playwright/test";
import { shoot, signInAt } from "./helpers/lc15-pages";

async function openCheck(page: Page, width: number, query = "&scrape=check") {
  await signInAt(page, width, "library", query);
  await page.getByRole("navigation").getByRole("button", { name: /^传输/ }).click();
  await page.locator(".mp-transfer-scope").getByRole("button", { name: "刮削", exact: true }).click();
  await expect(page.locator(".mp-scrape-page")).toBeVisible();
}

async function expectNoOverlap(page: Page) {
  const conflicts = await page.evaluate(() => {
    const visible = (element: Element) => element.getClientRects().length > 0;
    const overlaps = (left: DOMRect, right: DOMRect) =>
      left.left < right.right - 1 && left.right > right.left + 1
      && left.top < right.bottom - 1 && left.bottom > right.top + 1;
    const problems: string[] = [];
    const root = document.querySelector<HTMLElement>(".mp-scrape-page");
    if (!root) return ["missing scrape page"];
    const notices = [...root.querySelectorAll<HTMLElement>(".mp-inline-notice")].filter(visible);
    for (const notice of notices) {
      const box = notice.getBoundingClientRect();
      const message = notice.querySelector<HTMLElement>(".mp-notice-card-text");
      const action = notice.querySelector<HTMLElement>(".mp-notice-card-action");
      if (message && action && overlaps(message.getBoundingClientRect(), action.getBoundingClientRect())) {
        problems.push("notice text overlaps its action");
      }
      if (action) {
        const actionBox = action.getBoundingClientRect();
        if (actionBox.right > box.right + 1 || actionBox.bottom > box.bottom + 1) {
          problems.push("notice action leaves its notice");
        }
      }
      if (notice.scrollWidth > notice.clientWidth + 1) problems.push("notice text overflows");
    }
    const buttons = [...root.querySelectorAll<HTMLButtonElement>("button")].filter(visible);
    for (let left = 0; left < buttons.length; left += 1) {
      for (let right = left + 1; right < buttons.length; right += 1) {
        if (overlaps(buttons[left]!.getBoundingClientRect(), buttons[right]!.getBoundingClientRect())) {
          problems.push("visible buttons overlap");
        }
      }
    }
    const list = root.querySelector<HTMLElement>(".mp-task-list");
    if (list && visible(list)) {
      const listTop = list.getBoundingClientRect().top;
      for (const notice of notices) {
        if (notice.getBoundingClientRect().bottom > listTop + 1) problems.push("notice overlaps the work list");
      }
    }
    if (document.documentElement.scrollWidth - document.documentElement.clientWidth > 1) {
      problems.push("horizontal page overflow");
    }
    return problems;
  });
  expect(conflicts).toEqual([]);
}

for (const width of [1440, 980]) {
  test(`sbr_ui_site_check_${width}`, async ({ page }) => {
    await openCheck(page, width);
    const list = page.getByRole("listbox", { name: "刮削作品" });
    const rows = list.getByRole("option");
    await expect(rows).toHaveCount(2);
    await expect(rows.nth(0)).toContainText("需要验证 · JavLibrary");
    await expect(rows.nth(1)).toContainText("需要验证 · JavLibrary");
    await expect(page.getByText("JavLibrary 需要你验证一次，2 个作品在等")).toBeVisible();
    await expect(page.getByRole("button", { name: "去验证" })).toBeVisible();
    await expectNoOverlap(page);
    await shoot(page, `sbr-check-${width}-idle.png`);

    await page.getByRole("button", { name: "去验证" }).click();
    await expect(page.getByText("请在打开的窗口里完成验证，再点「同意する」确认年龄，通过后自动接着查")).toBeVisible();
    await expect(page.getByRole("button", { name: "等待验证…" })).toBeDisabled();
    await expect(rows.nth(0)).toContainText("等待验证 · JavLibrary");
    await expect(rows.nth(1)).toContainText("等待验证 · JavLibrary");
    await expectNoOverlap(page);
    await shoot(page, `sbr-check-${width}-waiting.png`);

    await expect(rows.nth(0)).toContainText("匹配", { timeout: 8_000 });
    await expect(rows.nth(1)).toContainText("匹配", { timeout: 8_000 });
    await expect(page.locator(".mp-scrape-page-lines .mp-inline-notice")).toHaveCount(0);
    await expectNoOverlap(page);
    await shoot(page, `sbr-check-${width}-passed.png`);
  });

  test(`sbr_r26_site_check_hint_without_waiting_works_${width}`, async ({ page }) => {
    await openCheck(page, width, "&scrape=writing&site=closed");
    const list = page.getByRole("listbox", { name: "刮削作品" });
    await expect(list.getByRole("option").first()).toBeVisible();
    await expect(list.getByRole("option").first()).toContainText("匹配");
    await expect(page.getByText("JavLibrary 需要你验证一次，之后优先用它查")).toBeVisible();
    await expect(page.getByRole("button", { name: "去验证" })).toBeEnabled();
    await expect(page.getByText(/需要验证 · JavLibrary|等待验证 · JavLibrary/)).toHaveCount(0);
    await expectNoOverlap(page);
    await shoot(page, `sbr-check-${width}-needed.png`);
  });
}
