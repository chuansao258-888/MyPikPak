import { expect, test, type Page } from "@playwright/test";

async function openUploadFolders(page: Page, lupState: "running" | "failures" | "scale", width: number) {
  await page.setViewportSize({ width, height: width < 1000 ? 720 : 900 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto(`/?scenario=m7b&lupState=${lupState}&chrome=hidden&delayMs=0`);
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
  await page.getByRole("navigation", { name: "主导航" }).getByRole("button", { name: /传输/ }).click();
  await expect(page.getByRole("heading", { name: "传输", exact: true })).toBeVisible();
  await page.getByRole("button", { name: "本地上传", exact: true }).click();
}

for (const width of [1440, 980] as const) {
  test(`lc106 running folder files at ${width}px: open, chips, scroll with pinned head, back`, async ({ page }) => {
    await openUploadFolders(page, "running", width);
    const row = page.getByRole("option", { name: /示例套图 012/ });
    await expect(row).toBeVisible();
    await row.getByRole("button", { name: "查看文件 示例套图 012" }).click();

    const heading = page.getByRole("heading", { name: "示例套图 012", exact: true });
    await expect(heading).toBeVisible();
    const headBefore = await heading.boundingBox();
    expect(headBefore).not.toBeNull();

    // Filter chips are visible and switch the window.
    await expect(page.getByRole("button", { name: "全部", exact: true })).toHaveAttribute("aria-pressed", "true");
    for (const label of [/正在传\s*2/, /等待\s*432/, /已完成\s*356/, /失败\s*0/]) {
      await expect(page.getByRole("button", { name: label })).toBeVisible();
    }
    await expect(page.getByRole("button", { name: /失败\s*0/ })).toBeDisabled();

    // Scroll to the end and verify the head stays pinned.
    const scroller = page.locator(".mp-content-scroll");
    for (let jump = 0; jump < 2; jump += 1) {
      await scroller.evaluate((el) => {
        el.scrollTop = el.scrollHeight;
        el.dispatchEvent(new Event("scroll"));
      });
      await page.waitForTimeout(150);
    }
    const headAfter = await heading.boundingBox();
    expect(headAfter).not.toBeNull();
    expect(Math.abs(headAfter!.y - headBefore!.y)).toBeLessThanOrEqual(4);

    // Back returns to the folder list.
    await page.getByRole("button", { name: "返回", exact: true }).click();
    await expect(page.getByRole("region", { name: "上传总览" })).toBeVisible();
    await expect(page.getByRole("option", { name: /示例套图 012/ })).toBeVisible();
  });

  test(`lc106 failures folder files at ${width}px: opens at failed, chips, scroll, back`, async ({ page }) => {
    await openUploadFolders(page, "failures", width);
    const row = page.getByRole("option", { name: /示例套图 011/ });
    await expect(row).toBeVisible();
    await row.getByRole("button", { name: "查看文件 示例套图 011" }).click();

    const heading = page.getByRole("heading", { name: "示例套图 011", exact: true });
    await expect(heading).toBeVisible();
    await expect(page.getByRole("button", { name: /失败\s*3/ })).toHaveAttribute("aria-pressed", "true");
    await expect(page.getByRole("button", { name: "重试", exact: true })).toHaveCount(1);

    const fileList = page.getByRole("list", { name: /示例套图 011/ });
    await expect(fileList.getByText("img_0123.jpg")).toBeVisible();

    // Switching to 已完成 shows completed files and scrolling keeps head pinned.
    const headBefore = await heading.boundingBox();
    await page.getByRole("button", { name: /已完成\s*797/ }).click();
    await expect(page.getByRole("button", { name: /已完成\s*797/ })).toHaveAttribute("aria-pressed", "true");
    const scroller = page.locator(".mp-content-scroll");
    for (let jump = 0; jump < 2; jump += 1) {
      await scroller.evaluate((el) => {
        el.scrollTop = el.scrollHeight;
        el.dispatchEvent(new Event("scroll"));
      });
      await page.waitForTimeout(150);
    }
    const headAfter = await heading.boundingBox();
    expect(headAfter).not.toBeNull();
    expect(Math.abs(headAfter!.y - headBefore!.y)).toBeLessThanOrEqual(4);

    await page.getByRole("button", { name: "返回", exact: true }).click();
    await expect(page.getByRole("region", { name: "上传总览" })).toBeVisible();
    await expect(page.getByRole("option", { name: /示例套图 011/ })).toBeVisible();
  });

  test(`lc106 scale folder files at ${width}px: middle row opens at top, back returns to same row`, async ({ page }) => {
    await openUploadFolders(page, "scale", width);
    await expect(page.getByRole("region", { name: "上传总览" })).toBeVisible();
    const scroller = page.locator(".mp-content-scroll");

    // Scroll the 2000-folder list to its middle.
    await scroller.evaluate((el) => {
      el.scrollTop = Math.floor(el.scrollHeight / 2);
      el.dispatchEvent(new Event("scroll"));
    });
    await page.waitForTimeout(200);

    // Pick a folder row that is currently visible in the middle of the list.
    const viewFolderBtn = page.getByRole("button", { name: /^查看文件 示例套图 \d+$/ }).nth(3);
    await expect(viewFolderBtn).toBeVisible();
    const label = await viewFolderBtn.getAttribute("aria-label");
    expect(label).not.toBeNull();
    const folderName = label!.replace(/^查看文件\s+/, "");
    await viewFolderBtn.click();

    await expect(page.getByRole("heading", { name: folderName, exact: true })).toBeVisible();
    const card = page.getByRole("region", { name: "文件夹上传总览" });
    await expect(card).toBeVisible();
    const fileList = page.getByRole("list", { name: new RegExp(folderName) });
    const firstFileRow = fileList.getByRole("listitem").first();
    await expect(firstFileRow).toBeVisible();

    const cardBox = await card.boundingBox();
    const rowBox = await firstFileRow.boundingBox();
    expect(cardBox).not.toBeNull();
    expect(rowBox).not.toBeNull();
    // The first file row is visible right below the summary card (not scrolled past it).
    expect(rowBox!.y).toBeGreaterThanOrEqual(cardBox!.y + cardBox!.height - 2);
    expect(rowBox!.y).toBeLessThanOrEqual(cardBox!.y + cardBox!.height + 80);

    // Back shows the same folder row again.
    await page.getByRole("button", { name: "返回", exact: true }).click();
    await expect(page.getByRole("region", { name: "上传总览" })).toBeVisible();
    await expect(page.getByRole("option", { name: new RegExp(folderName) })).toBeVisible();
  });
}
