import { expect, test, type Page } from "@playwright/test";

async function signIn(page: Page, scenario = "m5a-uploads", width = 1440) {
  await page.setViewportSize({ width, height: width < 1000 ? 700 : 900 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto(`/?scenario=${scenario}&chrome=hidden&delayMs=0`);
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
}

async function chooseFiles(page: Page) {
  await page.getByRole("button", { name: "上传", exact: true }).click();
  await page.getByRole("menuitem", { name: "上传文件", exact: true }).click();
  return page.getByRole("dialog", { name: "确认上传" });
}

// E2E-BASE K06/K07 ruling: enqueue stays on the current page until 查看.
async function openEnqueuedUpload(page: Page) {
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
  const notice = page.locator(".mp-toast");
  await expect(notice).toContainText("已加入上传队列 3 项");
  const view = notice.getByRole("button", { name: "查看", exact: true });
  await expect(view).toBeVisible();
  await view.click();
}

test("keyboard, 620px confirmation, draft retention, changed target and cancellation", async ({ page }) => {
  await signIn(page);
  const upload = page.getByRole("button", { name: "上传", exact: true });
  await upload.focus();
  await page.keyboard.press("Enter");
  const menu = page.getByRole("menu", { name: "本地上传" });
  await expect(menu.getByRole("menuitem")).toHaveCount(2);
  await page.keyboard.press("ArrowDown");
  await expect(menu.getByRole("menuitem", { name: "上传文件夹", exact: true })).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(upload).toBeFocused();
  const dialog = await chooseFiles(page);
  await expect(dialog.getByText(/已选择 3 项 \/ 展开 3 个文件/)).toBeVisible();
  await expect.poll(async () => Math.abs((await dialog.boundingBox())!.width - 620)).toBeLessThanOrEqual(2);
  await dialog.getByRole("button", { name: "添加文件", exact: true }).click();
  await expect(dialog.getByText(/已选择 3 项 \/ 展开 3 个文件/)).toBeVisible();
  await dialog.getByRole("button", { name: "添加文件夹" }).click();
  await expect(dialog.getByText("同名文件自动编号，已有文件不会被覆盖。 空文件夹不会在云端创建。")).toBeVisible();
  await dialog.getByRole("button", { name: "移除 展位平面图.png" }).click();
  await expect(dialog.getByText(/已选择 3 项 \/ 展开 3 个文件/)).toBeVisible();
  await dialog.getByRole("button", { name: "更改" }).click();
  const folder = page.getByRole("dialog", { name: "选择上传位置" });
  await folder.getByRole("option", { name: "旅行照片", exact: true }).click();
  await folder.getByRole("button", { name: "上传到此处" }).click();
  await expect(dialog.getByText("云盘 / 旅行照片")).toBeVisible();
  await dialog.getByRole("button", { name: "取消" }).click();
  await expect(dialog).toHaveCount(0);
  await page.getByRole("navigation").getByRole("button", { name: "传输", exact: true }).click();
  await page.getByRole("button", { name: "本地上传", exact: true }).click();
  await expect(page.getByText("暂无上传任务", { exact: true })).toBeVisible();
});

test("source reselect, unknown reconciliation and local-only removal", async ({ page }) => {
  await signIn(page, "m5a-upload-recovery");
  const initial = await chooseFiles(page);
  await initial.getByRole("button", { name: "开始上传 3 个文件" }).click();
  await openEnqueuedUpload(page);
  await expect(page.getByRole("heading", { name: "传输", exact: true })).toBeVisible();
  await expect(page.getByRole("button", { name: "本地上传", exact: true })).toHaveAttribute("aria-pressed", "true");
  const changed = page.getByRole("option").filter({ hasText: "本地源已变更" });
  const unknown = page.getByRole("option").filter({ hasText: "上传结果待核对" });
  await expect(changed).toBeVisible();
  await expect(unknown).toBeVisible();
  await expect(unknown.getByRole("button", { name: /重试/ })).toHaveCount(0);
  await changed.getByRole("button", { name: /重新选择此项/ }).click();
  const replacement = page.getByRole("dialog", { name: "确认上传" });
  await replacement.getByRole("button", { name: "开始上传 1 个文件" }).click();
  await expect(changed).toBeVisible();
  await unknown.hover();
  await unknown.getByRole("button", { name: /核对状态/ }).click();
  await expect(page.getByText("已核对，上传完成。")).toBeVisible();
  await changed.getByRole("button", { name: "更多操作 会议议程.pdf" }).click();
  await page.getByRole("menuitem", { name: "移除任务", exact: true }).click();
  const remove = page.getByRole("dialog", { name: "移除上传任务？" });
  await expect(remove.getByText("本地文件和已创建的云文件均不受影响。")).toBeVisible();
  await expect(remove.getByRole("checkbox")).toHaveCount(0);
  await expect.poll(async () => Math.abs((await remove.boundingBox())!.width - 620)).toBeLessThanOrEqual(2);
  await remove.getByRole("button", { name: "移除任务", exact: true }).click();
  await expect(changed).toHaveCount(0);
});

test("compact toolbar keeps upload resident and moves secondary actions to More", async ({ page }) => {
  await signIn(page, "m5a-uploads", 980);
  // UXC-A: the primary upload action stays on the toolbar; More keeps only the secondary actions.
  await expect(page.getByRole("button", { name: "上传", exact: true })).toBeVisible();
  await page.getByRole("button", { name: "更多操作", exact: true }).click();
  await expect(page.getByRole("menuitem", { name: "新建文件夹", exact: true })).toBeVisible();
  await expect(page.getByRole("menuitem", { name: "上传", exact: true })).toHaveCount(0);
  await expect(page.getByRole("menuitem", { name: "排序", exact: true })).toHaveCount(0);
  await page.keyboard.press("Escape");
  await page.getByRole("button", { name: "上传", exact: true }).click();
  await page.getByRole("menuitem", { name: "上传文件夹", exact: true }).click();
  await expect(page.getByRole("dialog", { name: "确认上传" })).toBeVisible();
});

test("upload accepted: stay on page and 查看 opens transfers, no remaining success capsule or batch result", async ({ page }) => {
  await signIn(page);
  const dialog = await chooseFiles(page);
  await dialog.getByRole("button", { name: "开始上传 3 个文件" }).click();
  await openEnqueuedUpload(page);
  await expect(page.getByRole("heading", { name: "传输", exact: true })).toBeVisible();
  await expect(page.getByRole("button", { name: "本地上传", exact: true })).toHaveAttribute("aria-pressed", "true");
  await expect(page.locator(".mp-toast")).toHaveCount(0);
  await expect(page.locator(".mp-batch-result")).toHaveCount(0);
});

// LC-4: the picked folder 旅行资料 is made to collide by creating a folder with its name first.
async function openFolderConflict(page: Page, width: number) {
  await signIn(page, "m5a-uploads", width);
  if (width < 1000) {
    await page.getByRole("button", { name: "更多操作", exact: true }).click();
    await page.getByRole("menuitem", { name: "新建文件夹", exact: true }).click();
  } else {
    await page.getByRole("button", { name: "新建文件夹", exact: true }).click();
  }
  const create = page.getByRole("dialog", { name: "新建文件夹" });
  await create.getByRole("textbox").fill("旅行资料");
  await create.getByRole("button", { name: "创建" }).click();
  await expect(create).toHaveCount(0);
  await expect(page.getByRole("option", { name: /旅行资料/ })).toBeVisible();
  // The upload can start from a scrolled list, so the notice may not depend on the top of the page.
  await page.getByTestId("content-scroll").evaluate((element) => { element.scrollTop = element.scrollHeight; });
  await page.getByRole("button", { name: "上传", exact: true }).click();
  await page.getByRole("menuitem", { name: "上传文件夹", exact: true }).click();
  await page.getByRole("dialog", { name: "确认上传" }).getByRole("button", { name: /^开始上传/ }).click();
  const conflict = page.getByRole("dialog", { name: "存在同名文件" });
  await expect(conflict).toBeVisible();
  return conflict;
}

for (const width of [1440, 980]) {
  test(`LC-4 取消上传 and Esc on the name conflict end the upload at ${width}px`, async ({ page }) => {
    const conflict = await openFolderConflict(page, width);
    const upload = page.getByRole("button", { name: "上传", exact: true });
    await conflict.getByRole("button", { name: "取消上传" }).click();
    await expect(page.getByRole("dialog")).toHaveCount(0);
    await expect(upload).toBeFocused();

    await upload.press("Enter");
    await page.getByRole("menuitem", { name: "上传文件夹", exact: true }).press("Enter");
    await page.getByRole("dialog", { name: "确认上传" }).getByRole("button", { name: /^开始上传/ }).click();
    await expect(conflict).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(page.getByRole("dialog")).toHaveCount(0);
    await expect(upload).toBeFocused();
  });

  test(`LC-4 跳过这些文件 with nothing left ends the upload and says so in view at ${width}px`, async ({ page }) => {
    const conflict = await openFolderConflict(page, width);
    await conflict.getByRole("button", { name: "跳过这些文件" }).click();
    await expect(page.getByRole("dialog")).toHaveCount(0);
    await expect(page.getByText("已跳过同名文件，未上传任何内容")).toBeInViewport({ ratio: 1 });
    await expect(page.getByRole("button", { name: "上传", exact: true })).toBeFocused();
    await page.screenshot({ path: `dist/playwright/m5a-uploads/conflict-skipped-${width}.png` });
  });
}
