import { expect, test, type Page } from "@playwright/test";

async function signIn(page: Page) {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("/?scenario=m5b&chrome=hidden&delayMs=0");
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
}

test("paged archive listing ignores hostile paths, navigates folders and supports keyboard back", async ({ page }) => {
  await signIn(page);
  await page.getByRole("option", { name: /配乐参考\.zip/ }).dblclick();
  await expect(page.getByText("在线解压 · 压缩包预览", { exact: true })).toBeVisible();
  await expect(page.getByRole("heading", { name: "归档包.zip", exact: true })).toBeVisible();
  const list = page.getByRole("list", { name: "压缩包条目列表" });
  await expect(list.getByRole("listitem")).toHaveCount(4);
  await expect(page.getByText("已加载 4 项", { exact: true })).toBeVisible();
  await expect(page.getByText("已选 4 项", { exact: true })).toBeVisible();

  await page.getByRole("button", { name: "加载更多", exact: true }).click();
  await expect(page.getByText("已加载 5 项", { exact: true })).toBeVisible();
  await expect(page.getByText("已忽略不安全的压缩包路径。", { exact: true })).toBeVisible();
  await page.getByRole("button", { name: "加载更多", exact: true }).click();
  await expect(page.getByRole("button", { name: "加载更多", exact: true })).toHaveCount(0);
  await expect(page.getByText("已加载 5 项", { exact: true })).toBeVisible();
  await expect(list.getByText("escape.bin")).toHaveCount(0);
  await expect(list.getByText("abs.bin")).toHaveCount(0);
  await expect(list.getByText("C:evil.exe")).toHaveCount(0);
  await expect(list.getByText("back", { exact: false })).toHaveCount(0);
  await expect(page.getByText("已选 5 项", { exact: true })).toBeVisible();

  await page.getByRole("button", { name: "取消全选", exact: true }).click();
  await expect(page.getByText("已选 0 项", { exact: true })).toBeVisible();
  await page.getByRole("button", { name: "全选", exact: true }).click();
  await expect(page.getByText("已选 5 项", { exact: true })).toBeVisible();

  await page.getByRole("button", { name: "打开 docs", exact: true }).click();
  const breadcrumb = page.getByRole("navigation", { name: "压缩包路径" });
  await expect(breadcrumb.getByRole("button", { name: "docs", exact: true })).toBeVisible();
  await expect(list.getByRole("listitem")).toHaveCount(2);
  await expect(page.getByText("已加载 2 项", { exact: true })).toBeVisible();
  await expect(page.getByText("已忽略不安全的压缩包路径。", { exact: true })).toBeVisible();
  await expect(list.getByText("guide.pdf", { exact: true })).toBeVisible();

  await breadcrumb.focus();
  await page.keyboard.press("Backspace");
  await expect(page.getByText("已加载 4 项", { exact: true })).toBeVisible();
  await expect(breadcrumb.getByRole("button", { name: "docs", exact: true })).toHaveCount(0);

  await page.getByRole("button", { name: "返回文件", exact: true }).first().click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
});

test("encrypted archive unlocks with the transient password and extracts to the chosen folder", async ({ page }) => {
  await signIn(page);
  await page.getByRole("option", { name: /剪辑工程模板\.zip/ }).dblclick();
  const passwordDialog = page.getByRole("dialog", { name: "在线解压 · 需要密码" });
  await expect(passwordDialog).toBeVisible();
  await expect(page.getByText("该压缩包已加密", { exact: true })).toBeVisible();
  await passwordDialog.getByLabel("压缩包密码").fill("wrong");
  await passwordDialog.getByRole("button", { name: "解锁", exact: true }).click();
  await expect(page.getByText("密码不正确，请重新输入。", { exact: true })).toBeVisible();
  await passwordDialog.getByLabel("压缩包密码").fill("synthetic-pass");
  await passwordDialog.getByRole("button", { name: "解锁", exact: true }).click();
  await expect(passwordDialog).toHaveCount(0);
  await expect(page.getByRole("heading", { name: "加密包.zip", exact: true })).toBeVisible();
  const list = page.getByRole("list", { name: "压缩包条目列表" });
  await expect(list.getByRole("listitem")).toHaveCount(1);
  await expect(page.getByText("已加载 1 项", { exact: true })).toBeVisible();
  await expect(page.locator('input[type="password"]')).toHaveCount(0);
  const storage = await page.evaluate(() => `${JSON.stringify(localStorage)}${JSON.stringify(sessionStorage)}`);
  expect(storage).not.toContain("synthetic-pass");

  await page.getByRole("button", { name: "解压", exact: true }).click();
  const picker = page.getByRole("dialog", { name: "选择解压位置" });
  await expect(picker).toBeVisible();
  await expect(picker.getByRole("option", { name: "根目录", exact: true })).toHaveCount(0);
  await picker.getByRole("option", { name: "旅行照片", exact: true }).click();
  await picker.getByRole("button", { name: "解压到此处", exact: true }).click();
  const confirm = page.getByRole("region", { name: "在线解压" });
  await expect(confirm.getByText("已选 1 项", { exact: true })).toBeVisible();
  await expect(confirm.getByText("将解压到「旅行照片」。", { exact: true })).toBeVisible();
  await confirm.getByRole("button", { name: "确认解压", exact: true }).click();

  const panel = page.getByRole("region", { name: "解压进度" });
  await expect(panel.getByText("解压任务 · 处理中", { exact: true })).toBeVisible();
  await expect(panel.getByText("解压完成", { exact: true })).toBeVisible({ timeout: 10_000 });
  await panel.getByRole("button", { name: "查看处理结果", exact: true }).click();
  await expect(page.getByRole("heading", { name: "旅行照片", exact: true })).toBeVisible();
  await expect(page.getByRole("option", { name: /海湾清晨\.jpg/ })).toBeVisible();
});
