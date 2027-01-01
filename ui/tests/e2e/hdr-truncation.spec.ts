import path from "node:path";
import { expect, test, type Page } from "@playwright/test";
import { splitDirLabel } from "../../src/features/settings/splitDirLabel";

async function signInM7b(page: Page, width: number) {
  await page.setViewportSize({ width, height: 700 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("/?scenario=m7b&chrome=hidden&delayMs=0");
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
}

function downloadFolderRow(page: Page) {
  return page
    .getByRole("dialog", { name: "设置" })
    .locator(".mp-setting-row")
    .filter({ has: page.getByText("默认下载目录", { exact: true }) });
}

async function openSettings(page: Page) {
  const settingsBtn = page.getByRole("button", { name: "设置" });
  try {
    await settingsBtn.click({ timeout: 2_000 });
  } catch {
    const clicked = await page.evaluate(() => {
      const button = Array.from(document.querySelectorAll("button")).find(
        (candidate) =>
          candidate.getAttribute("aria-label") === "设置" || candidate.textContent?.trim() === "设置",
      );
      button?.click();
      return Boolean(button);
    });
    expect(clicked).toBe(true);
  }
  await expect(page.getByRole("dialog", { name: "设置" })).toBeVisible();
}

const longDirPath = "D:\\Users\\someone\\Downloads\\MyPikPak 下载\\2026 夏季归档\\旅行照片原片";

for (const width of [1440, 980]) {
  test(`hdr_4_dir_tail_visible_at_${width}`, async ({ page }) => {
    await signInM7b(page, width);
    await openSettings(page);
    await page.getByRole("dialog", { name: "设置" }).getByRole("button", { name: "下载到 PC" }).click();

    const row = downloadFolderRow(page);
    const label = row.locator(".mp-dir-label");
    await expect(label).toBeVisible();

    // No preview hook sets a custom directory label, so mirror what the component renders.
    const { head, tail } = splitDirLabel(longDirPath);
    await label.evaluate(
      (node, parts) => {
        node.setAttribute("title", parts.fullPath);
        node.querySelector(".mp-dir-head")!.textContent = parts.head;
        node.querySelector(".mp-dir-tail")!.textContent = parts.tail;
      },
      { fullPath: longDirPath, head, tail },
    );

    const tailMetrics = await row.locator(".mp-dir-tail").evaluate((element) => ({
      text: element.textContent,
      scrollWidth: element.scrollWidth,
      clientWidth: element.clientWidth,
    }));
    expect(tailMetrics.text).toBe(tail);
    expect(tailMetrics.scrollWidth).toBeLessThanOrEqual(tailMetrics.clientWidth);

    const controlBox = await row.locator(".mp-dir-control").boundingBox();
    expect(controlBox).not.toBeNull();
    if (width === 1440) {
      expect(controlBox!.width).toBeGreaterThan(340);
    }

    await expect(label).toHaveAttribute("title", longDirPath);
    // HDR-4: head + tail read as the full path once; no hidden spans, no unsupported aria-label on a span.
    await expect(label).toHaveText(longDirPath);
    await expect(label.locator("[aria-hidden]")).toHaveCount(0);

    const textBox = await row.locator(".mp-setting-row-text").boundingBox();
    expect(textBox).not.toBeNull();
    expect(textBox!.width).toBeGreaterThanOrEqual(279);
  });

  test(`LC-12 a two-character folder name is not cut at ${width}`, async ({ page }) => {
    await signInM7b(page, width);
    await page.setViewportSize({ width, height: width === 1440 ? 900 : 720 });
    await openSettings(page);
    await page.getByRole("dialog", { name: "设置" }).getByRole("button", { name: "下载到 PC" }).click();
    const row = downloadFolderRow(page);
    const label = row.locator(".mp-dir-label");
    await expect(label).toHaveText("下载");
    await expect(label).toHaveAttribute("title", "下载");
    await page.screenshot({
      path: path.resolve(import.meta.dirname, `../../dist/playwright/lc15/settings-dir-${width}.png`), animations: "disabled",
    });
    const tail = await row.locator(".mp-dir-tail").evaluate((element) => ({
      scrollWidth: element.scrollWidth, clientWidth: element.clientWidth,
    }));
    expect(tail.scrollWidth).toBeLessThanOrEqual(tail.clientWidth);
  });

  test(`hdr_5_viewer_title_fills_bar_at_${width}`, async ({ page }) => {
    await page.setViewportSize({ width, height: 700 });
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/?scenario=viewer-image-ok&chrome=hidden&delayMs=0");
    await expect(page.getByText("4032 × 3024")).toBeVisible();

    await page.mouse.move(Math.floor(width / 2), 2);
    await expect(page.locator(".mp-viewer-topbar")).not.toHaveClass(/mp-viewer-topbar--hidden/);

    const longName = "旅行照片原片与视频素材汇总".repeat(12);
    await page.locator(".mp-viewer-title").evaluate((node, value) => {
      node.textContent = value;
      node.setAttribute("title", value);
    }, longName);

    const geometry = await page.evaluate(() => {
      const title = document.querySelector(".mp-viewer-title")!;
      const actions = document.querySelector(".mp-viewer-topbar-actions")!;
      const titleBox = title.getBoundingClientRect();
      const actionsBox = actions.getBoundingClientRect();
      const style = getComputedStyle(title);
      return {
        gap: actionsBox.left - titleBox.right,
        clientWidth: title.clientWidth,
        scrollWidth: title.scrollWidth,
        textOverflow: style.textOverflow,
        whiteSpace: style.whiteSpace,
      };
    });

    expect(geometry.gap).toBeGreaterThanOrEqual(11);
    expect(geometry.gap).toBeLessThanOrEqual(13);
    expect(geometry.scrollWidth).toBeGreaterThan(geometry.clientWidth);
    expect(geometry.textOverflow).toBe("ellipsis");
    expect(geometry.whiteSpace).toBe("nowrap");
  });
}