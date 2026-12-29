import { expect, test, type Page } from "@playwright/test";

// LC-115 / CLIP-3d e2e: a clipboard share hit opens the shared card dialog
// without exposing the share code or password anywhere in the page or
// attributes; saving names the landing folder and closing suppresses repeats.
async function signIn(page: Page) {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("/?scenario=m7a&delayMs=0&clipboardShare=share");
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
}

function fireFocus(page: Page) {
  return page.evaluate(() => { window.dispatchEvent(new Event("focus")); });
}

function shareDialog(page: Page) {
  return page.locator(".mp-clipboard-share-dialog");
}

test("CLIP-3d modal dialog saves a share without exposing code or password", async ({ page }) => {
  await signIn(page);
  const dialog = shareDialog(page);
  await expect(dialog).toBeVisible();
  await expect(dialog.locator(".mp-clipboard-link-card")).toBeVisible();
  await expect(dialog.locator(".mp-clipboard-preview")).toBeVisible();
  await expect(dialog).toContainText("夏日旅行");
  await expect(dialog).toContainText("128 个文件");

  const leaked = await page.evaluate(() => {
    const secrets = ["CLIP1DEMO0000000000A", "k7f2", "mypikpak.com/s/"];
    const bodyText = document.body.innerText ?? "";
    for (const secret of secrets) {
      if (bodyText.includes(secret)) return secret;
    }
    for (const el of document.querySelectorAll("*")) {
      for (const attr of el.attributes) {
        for (const secret of secrets) {
          if (attr.value.includes(secret)) return `${attr.name}:${secret}`;
        }
      }
    }
    return null;
  });
  expect(leaked).toBeNull();

  await dialog.getByRole("button", { name: "转存到网盘", exact: true }).click();
  // LC-124: the dialog closes immediately and the result arrives as a toast notice.
  await expect(dialog).toHaveCount(0);
  await expect(page.locator(".mp-toast")).toContainText("已保存到「Pack From Shared」", { timeout: 5_000 });
  await expect(page.locator(".mp-toast").getByRole("button", { name: "查看文件夹", exact: true })).toBeVisible();
});

test("CLIP-3d closing the share card suppresses the same hit on refocus", async ({ page }) => {
  await signIn(page);
  const dialog = shareDialog(page);
  await expect(dialog).toBeVisible();
  await expect(dialog.locator(".mp-clipboard-preview")).toBeVisible();
  await dialog.locator(".mp-clipboard-close button").click();
  await expect(dialog).toHaveCount(0);
  // Same clipboard content after the throttle window: no re-prompt.
  await page.waitForTimeout(2_200);
  await fireFocus(page);
  await expect(shareDialog(page)).toHaveCount(0);
});
