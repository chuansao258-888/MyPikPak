import { expect, test, type Locator } from "@playwright/test";

const longName = "旅行照片非常长的文件夹名称".repeat(18);
const veryLongName = `${longName}${longName}`;

async function setTitle(title: Locator, name: string) {
  await title.evaluate((node, value) => {
    node.textContent = value;
    node.setAttribute("title", value);
  }, name);
}

async function headerGeometry(title: Locator, viewportWidth: number) {
  return title.evaluate((node, selector) => {
    const titleBox = node.getBoundingClientRect();
    const group = node.closest(".mp-content-title-group")!;
    const toggleBox = group.querySelector(selector)!.getBoundingClientRect();
    const sort = group.querySelector<HTMLElement>(".mp-sort-trigger");
    // HDR-1: the bound applies to the first control after the title (sort when present, else the toggle).
    const firstX = sort ? sort.getBoundingClientRect().x : toggleBox.x;
    return { titleX: titleBox.x, titleWidth: titleBox.width, toggleX: toggleBox.x, firstX,
      sortWidth: sort ? sort.getBoundingClientRect().width : 0 };
  }, ".mp-view-toggle").then((geometry) => ({
    ...geometry,
    bound: geometry.titleX + Math.min(320, viewportWidth * 0.32) + 12,
  }));
}

for (const width of [1440, 980]) {
  test(`hdr_1_files_title_bounds_controls_at_${width}`, async ({ page }) => {
    await page.setViewportSize({ width, height: 700 });
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/?scenario=long-title&chrome=hidden&delayMs=0");
    await page.getByRole("button", { name: "使用 Google 登录" }).click();
    await page.getByRole("option", { name: /旅行照片非常长/ }).dblclick();

    const header = page.locator(".mp-content-title-row:visible");
    const title = header.locator(".mp-page-title");
    const originalName = await title.getAttribute("title");
    await expect(title).toHaveAttribute("title", originalName!);

    await setTitle(title, "短文件夹");
    const short = await headerGeometry(title, width);
    expect(short.toggleX).toBeCloseTo(short.titleX + short.titleWidth + short.sortWidth + (short.sortWidth ? 24 : 12), 0);

    await setTitle(title, longName);
    const long = await headerGeometry(title, width);
    const maxTitleWidth = Math.min(320, width * 0.32);
    expect(long.titleWidth).toBeLessThanOrEqual(maxTitleWidth + 1);
    expect(long.titleWidth).toBeGreaterThanOrEqual(maxTitleWidth - 1);
    expect(long.firstX).toBeLessThanOrEqual(long.bound + 1);

    await setTitle(title, veryLongName);
    const veryLong = await headerGeometry(title, width);
    expect(veryLong.firstX).toBeCloseTo(long.firstX, 0);
    expect(veryLong.toggleX).toBeCloseTo(long.toggleX, 0);
    expect(veryLong.firstX).toBeLessThanOrEqual(veryLong.bound + 1);
    await expect(title).toHaveCSS("white-space", "nowrap");
    await expect(title).toHaveCSS("text-overflow", "ellipsis");
    await expect(title).toHaveAttribute("title", veryLongName);
  });

  test(`ru_09_trash_and_files_toggle_match_at_${width}`, async ({ page }) => {
    await page.setViewportSize({ width, height: 700 });
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/?scenario=m4-writes&chrome=hidden&delayMs=0");
    await page.getByRole("button", { name: "使用 Google 登录" }).click();
    const filesToggle = page.locator(".mp-content-title-row:visible .mp-view-toggle");
    await expect(filesToggle).toBeVisible();
    await page.getByRole("navigation").getByRole("button", { name: "回收站", exact: true }).click();
    const trashToggle = page.locator(".mp-content-title-row:visible .mp-view-toggle");
    await expect(trashToggle).toBeVisible();

    const compare = async () => {
      const files = await filesToggle.evaluate((group) => ({
        html: group.innerHTML,
        buttons: Array.from(group.querySelectorAll("button")).map((button) => ({
          className: button.className,
          pressed: button.getAttribute("aria-pressed"),
          color: getComputedStyle(button).color,
          background: getComputedStyle(button).backgroundColor,
        })),
      }));
      const trash = await trashToggle.evaluate((group) => ({
        html: group.innerHTML,
        buttons: Array.from(group.querySelectorAll("button")).map((button) => ({
          className: button.className,
          pressed: button.getAttribute("aria-pressed"),
          color: getComputedStyle(button).color,
          background: getComputedStyle(button).backgroundColor,
        })),
      }));
      expect(trash).toEqual(files);
    };

    for (const label of ["网格视图", "列表视图"]) {
      await filesToggle.getByRole("button", { name: label }).click();
      await trashToggle.getByRole("button", { name: label }).click();
      await compare();
    }
  });
}

test("transfers retains its spaced header", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/?scenario=m5a-uploads&chrome=hidden&delayMs=0");
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await page.getByRole("navigation").getByRole("button", { name: "传输", exact: true }).click();
  const group = page.locator(".mp-transfers-page .mp-content-title-group");
  await expect(group).toBeVisible();
  await expect(group).toHaveCSS("justify-content", "space-between");
  await expect(group.locator(".mp-page-title")).toHaveCSS("max-width", "none");
});
