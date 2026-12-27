import { expect, test, type Page } from "@playwright/test";
import { expectSingleOpenBar } from "./helpers/selectionBar";

async function openPausedRemoval(page: Page, width: number) {
  await page.setViewportSize({ width, height: width === 980 ? 700 : 900 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("/?scenario=transfer-mixed&chrome=hidden&delayMs=0");
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await page.getByRole("navigation").getByRole("button", { name: "传输", exact: true }).click();
  await expect(page.getByRole("heading", { name: "传输", exact: true })).toBeVisible();
  const row = page.locator(".mp-task-row").filter({ hasText: "拍摄清单.pdf" });
  await expect(row).toBeVisible();
  await row.click();
  await (await expectSingleOpenBar(page)).getByRole("button", { name: "删除", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "移除下载记录" });
  await expect(dialog).toBeVisible();
  return dialog;
}

for (const width of [1440, 980]) {
  test(`chk_1_checkbox_aligns_and_follows_theme_at_${width}`, async ({ page }) => {
    const dialog = await openPausedRemoval(page, width);
    const checkbox = dialog.getByRole("checkbox", { name: "同时删除本地文件" });
    await expect(checkbox).toBeVisible();
    await expect(checkbox).toBeEnabled();
    await expect(checkbox).not.toBeChecked();

    const alignment = await dialog.locator(".mp-checkbox-label").evaluate((label) => {
      const box = label.closest(".mp-checkbox")!.querySelector(".mp-checkbox-box") as HTMLElement;
      const text = label.firstChild as Text;
      const range = document.createRange();
      range.setStart(text, 0);
      range.setEnd(text, text.textContent?.length ?? 0);
      const firstLine = range.getClientRects()[0]!;
      const boxRect = box.getBoundingClientRect();
      return {
        boxCenter: boxRect.top + boxRect.height / 2,
        firstLineCenter: firstLine.top + firstLine.height / 2,
      };
    });
    expect(Math.abs(alignment.boxCenter - alignment.firstLineCenter)).toBeLessThanOrEqual(1);

    await checkbox.check();
    const colors = await dialog.locator(".mp-checkbox-box").evaluate((box) => {
      const raw = getComputedStyle(document.documentElement).getPropertyValue("--color-accent").trim();
      const probe = document.createElement("span");
      probe.style.backgroundColor = raw;
      document.body.appendChild(probe);
      const accent = getComputedStyle(probe).backgroundColor;
      probe.remove();
      return { accent, checked: getComputedStyle(box).backgroundColor };
    });
    expect(colors.checked).toBe(colors.accent);
  });
}

// CHK-1 R4: a modal <dialog> is inset:0 + margin:auto, so height:auto stretched these two to max-height.
for (const width of [1440, 980]) {
  test(`chk_1_transfer_dialogs_fit_content_at_${width}`, async ({ page }) => {
    const height = width === 980 ? 700 : 900;
    const removal = await openPausedRemoval(page, width);
    await page.waitForTimeout(400);
    const removalBox = await removal.boundingBox();
    expect(removalBox!.height).toBeLessThan(height - 32 - 100);
    // Shared shell fit-content: the panel height matches its stacked header/body/footer
    // content instead of stretching to the mask's max-height.
    const removalFitDelta = await removal.evaluate((panel) =>
      Math.abs(panel.clientHeight - Array.from(panel.children)
        .reduce((sum, child) => sum + (child as HTMLElement).getBoundingClientRect().height, 0)));
    expect(removalFitDelta).toBeLessThanOrEqual(2);
    await page.keyboard.press("Escape");
    await expect(removal).toBeHidden();

    await page.getByRole("navigation").getByRole("button", { name: "全部文件", exact: true }).click();
    await page.getByRole("option").first().click();
    await page.getByRole("button", { name: "下载到 PC" }).click();
    const download = page.getByRole("dialog", { name: "下载到 PC" });
    await expect(download).toBeVisible();
    await page.waitForTimeout(400);
    const downloadBox = await download.boundingBox();
    expect(downloadBox!.height).toBeLessThan(height - 32 - 100);
    const downloadFitDelta = await download.evaluate((panel) =>
      Math.abs(panel.clientHeight - Array.from(panel.children)
        .reduce((sum, child) => sum + (child as HTMLElement).getBoundingClientRect().height, 0)));
    expect(downloadFitDelta).toBeLessThanOrEqual(2);
  });
}
