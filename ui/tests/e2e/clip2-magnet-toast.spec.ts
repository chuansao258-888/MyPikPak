import { expect, test, type Page } from "@playwright/test";

// CLIP-3a/3c e2e (R-CLD1, LNK-3/LNK-5): the Rust clipboard detector emits the
// in-page hit event instead of the workspace polling on window focus. The
// preview host stands in for that event by replaying its fixture once on
// subscribe, so these tests no longer dispatch a focus event to open the card.

const VIEWPORTS = [
  { label: "1440", width: 1440, height: 900 },
  { label: "980", width: 980, height: 900 },
] as const;

async function signIn(page: Page, width: number) {
  await page.setViewportSize({ width, height: 900 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("/?scenario=m7b&delayMs=0&clipboardMagnet=magnet");
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
}

function magnetDialog(page: Page) {
  return page.locator(".mp-clipboard-magnet-dialog");
}

for (const viewport of VIEWPORTS) {
  test.describe(`CLIP-3c @${viewport.label}`, () => {
    test.use({ viewport: { width: viewport.width, height: viewport.height } });

    test("CLIP-3c 云下载 closes immediately and reports via notice", async ({ page }) => {
      await signIn(page, viewport.width);
      const dialog = magnetDialog(page);
      await expect(dialog).toBeVisible();
      const card = dialog.locator(".mp-clipboard-preview");
      await expect(card).toHaveAttribute("data-phase", "confirm");
      await expect(card).toContainText("演示磁力链接");
      // CLIP-3c: the short fingerprint badge replaces the old raw capsule.
      await expect(card).toContainText("a1b2c3d4");
      // CLIP-2b: the raw magnet URI never reaches the renderer.
      await expect(dialog).not.toContainText("magnet:?");
      // LNK-3: the folder row reads 云下载位置.
      await expect(dialog).toContainText("云下载位置");
      await expect(dialog.getByRole("button", { name: "修改" })).toBeVisible();
      await expect(dialog.getByRole("button", { name: "高级添加", exact: true })).toBeEnabled();

      await dialog.getByRole("button", { name: "云下载", exact: true }).click();
      // LC-124: the dialog closes in the same frame and the result is a toast notice.
      await expect(dialog).toHaveCount(0);
      const toast = page.locator(".mp-toast");
      await expect(toast).toContainText("已加入云下载", { timeout: 5_000 });
      const viewAction = toast.getByRole("button", { name: "查看云下载", exact: true });
      await expect(viewAction).toBeVisible();
      await viewAction.click();
      await expect(page.getByRole("group", { name: "传输队列" }).getByRole("button", { name: "云下载", pressed: true })).toBeVisible();
    });

    test("CLIP-3c 高级添加 prefills CloudCreateDialog", async ({ page }) => {
      await signIn(page, viewport.width);
      const dialog = magnetDialog(page);
      await expect(dialog).toBeVisible();
      await dialog.getByRole("button", { name: "高级添加", exact: true }).click();
      await expect(dialog).toHaveCount(0);
      const create = page.getByRole("dialog", { name: "粘贴链接或打开种子" });
      await expect(create).toBeVisible();
      await expect(create.getByText("演示磁力链接")).toBeVisible();
      await expect(create).toContainText("下载到云盘");
      // Prefilled, not submitted: one row waits for the user's 提交.
      await expect(create.getByRole("button", { name: "添加 1 个任务" })).toBeEnabled();
      await create.getByRole("button", { name: "添加 1 个任务" }).click();
      await expect(create).toHaveCount(0);
      await expect(page.locator(".mp-toast")).toContainText("已加入云下载", { timeout: 5_000 });
    });

    test("CLIP-3c close suppresses the same link", async ({ page }) => {
      await signIn(page, viewport.width);
      const dialog = magnetDialog(page);
      await expect(dialog).toBeVisible();
      // LNK-3/H0 L23: the close button over the cover replaces 忽略.
      await dialog.getByRole("button", { name: "关闭", exact: true }).click();
      await expect(dialog).toHaveCount(0);
      // R-CLD2: the 12 h group de-dupe lives in Rust; the preview replays its
      // fixture only once, so no second prompt appears.
      await page.waitForTimeout(500);
      await page.evaluate(() => window.dispatchEvent(new Event("focus")));
      await expect(magnetDialog(page)).toHaveCount(0);
      await expect(page.getByRole("dialog", { name: "粘贴链接或打开种子" })).toHaveCount(0);
    });
  });
}
