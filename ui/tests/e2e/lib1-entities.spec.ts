import { expect, test } from "@playwright/test";
import { openLibraryImport } from "./helpers/library";

for (const width of [1440, 980]) {
  test(`LIB-B06/B07/B20 entity pages, metadata links and tag editing at ${width}`, async ({ page }, testInfo) => {
    await page.setViewportSize({ width, height: width === 980 ? 720 : 900 });
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/?scenario=library&chrome=hidden&delayMs=0", { timeout: 15_000 });
    const button = (name: string) => page.getByRole("button", { name, exact: true });
    const shot = async (name: string) => {
      const path = testInfo.outputPath(`${name}.png`);
      await page.screenshot({ path });
      await testInfo.attach(name, { path, contentType: "image/png" });
    };
    await button("使用 Google 登录").click();
    await button("影库").click();
    await openLibraryImport(page, width);
    const dialog = page.getByRole("dialog", { name: "导入到影库" });
    for (const name of ["A", "B"]) await dialog.getByRole("button", { name: `选择 影库示例 ${name}` }).click();
    await dialog.getByRole("button", { name: "导入", exact: true }).click();
    await expect(page.locator(".mp-work-poster-card").first()).toBeVisible();

    const segments = page.locator(".mp-page-header-trailing .mp-segmented");
    await segments.getByRole("button", { name: "演员", exact: true }).click();
    await expect(page.locator(".mp-lib-actor-grid")).toBeVisible();
    await expect(page.locator(".mp-lib-actor")).toHaveCount(12);
    await expect(page.locator(".mp-lib-actor").first()).toContainText("部作品");
    await shot("actors");

    await page.getByRole("option", { name: /桜井みお/ }).dblclick();
    await expect(page.locator(".mp-lib-entity-header h1")).toHaveText("桜井みお");
    await expect(page.locator(".mp-lib-entity-header")).toContainText("部作品");
    await shot("entity");

    const picker = page.locator(".mp-library-entity-pickers");
    await picker.getByRole("button", { name: /^标签/ }).click();
    await page.getByRole("menuitemcheckbox", { name: /单体作品/ }).click();
    await expect(page.locator(".mp-work-poster-card").first()).toBeVisible();
    await expect(picker.getByRole("button", { name: /标签：单体作品/ })).toBeVisible();

    await page.keyboard.press("Alt+ArrowLeft");
    await expect(page.locator(".mp-lib-actor-grid")).toBeVisible();
    await expect(page.locator(".mp-lib-entity-header")).toHaveCount(0);

    await segments.getByRole("button", { name: "标签", exact: true }).click();
    await expect(page.locator(".mp-lib-tag-list")).toBeVisible();
    // LUR2-8/CONS-R14: a tag item opens its entity page on double-click; the
    // segment highlight follows the tag kind.
    await page.getByRole("option", { name: /剧情/ }).dblclick();
    await expect(page.locator(".mp-lib-entity-header h1")).toHaveText("剧情");
    await expect(segments.getByRole("button", { name: "标签", exact: true })).toHaveAttribute("aria-pressed", "true");

    const card = page.locator('.mp-work-poster-card[data-work-id="lib-work-05"]');
    await card.evaluate((node) => node.scrollIntoView({ block: "center" }));
    await card.locator("button.mp-work-poster").dblclick();
    const meta = page.getByLabel("作品元数据");
    await expect(meta).toBeVisible();
    await shot("work-meta");

    await expect(meta.getByRole("button", { name: /監督示例/ })).toBeVisible();
    await expect(meta.locator(".mp-lib-meta-link").filter({ hasText: "一日彼女" })).toBeVisible();
    await expect(meta.getByRole("button", { name: /橘まどか/ }).first()).toBeVisible();
    await expect(meta.locator(".mp-lib-tag-name").first()).toBeVisible();

    const more = meta.getByRole("button", { name: /显示其余/ });
    await expect(more).toBeVisible();
    await more.click();
    await expect(meta.getByRole("button", { name: "收起", exact: true })).toBeVisible();

    await meta.getByRole("button", { name: "添加标签", exact: true }).click();
    const input = meta.getByRole("textbox", { name: "输入标签名" });
    await input.fill("新标签");
    await input.press("Enter");
    await expect(meta.getByRole("button", { name: "新标签", exact: true })).toBeVisible();
    await meta.getByRole("button", { name: "删除标签 新标签" }).click();
    await expect(meta.getByRole("button", { name: "新标签", exact: true })).toHaveCount(0);
  });
}