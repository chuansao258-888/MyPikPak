import { expect, test } from "@playwright/test";
import { confirmScrapeOptions, lookUpOneByOne, openLibraryImport, openScrapePage } from "./helpers/library";

// FB-04 (2026-12-19): scrape preview card alignment — checkbox box and label
// share one vertical centre (<= 1.5 px), the status pill is a compact 24 px
// badge on its own line under the title, starting where the title text starts (UI-77), and 取消 / 写入云盘 are the same shared Button size.
for (const width of [1440, 980]) {
  test(`FB-04 scrape card alignment at ${width}`, async ({ page }) => {
    test.setTimeout(60_000);
    await page.setViewportSize({ width, height: width === 980 ? 720 : 900 });
    await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/?scenario=library&chrome=hidden&delayMs=0", { timeout: 15_000 });
    const button = (name: string) => page.getByRole("button", { name, exact: true });
    await button("使用 Google 登录").click();
    await button("影库").click();
    await openLibraryImport(page, width);
    const dialog = page.getByRole("dialog", { name: "导入到影库" });
    for (const name of ["A", "B"]) await dialog.getByRole("button", { name: `选择 影库示例 ${name}` }).click();
    await dialog.getByRole("button", { name: "导入", exact: true }).click();
    const panel = await lookUpOneByOne(page, 1);
    await expect(panel.getByRole("button", { name: "写入云盘" })).toBeVisible();

    const metrics = await panel.evaluate((node) => {
      const visible = (el: Element) => {
        const rect = el.getBoundingClientRect();
        return rect.width > 0 && rect.height > 0;
      };
      const centre = (el: Element) => {
        const rect = el.getBoundingClientRect();
        return rect.top + rect.height / 2;
      };
      const checkboxes = [...node.querySelectorAll<HTMLElement>(".mp-checkbox")].filter(visible)
        .map((checkbox) => {
          const box = checkbox.querySelector<HTMLElement>(".mp-checkbox-box")!;
          const label = checkbox.querySelector<HTMLElement>(".mp-checkbox-label")!;
          return {
            label: label.textContent ?? "",
            delta: Math.abs(centre(box) - centre(label)),
          };
        });
      const badges = [...node.querySelectorAll<HTMLElement>(".mp-scrape-row .mp-scrape-badge")].filter(visible)
        .map((badge) => {
          const line = badge.closest<HTMLElement>(".mp-scrape-status")!;
          const title = badge.closest(".mp-scrape-row")!.querySelector<HTMLElement>(".mp-checkbox-label, .mp-scrape-title")!.getBoundingClientRect();
          const rect = badge.getBoundingClientRect();
          return {
            height: rect.height,
            below: rect.top - title.bottom,
            indentDelta: Math.abs(line.getBoundingClientRect().left - title.left),
          };
        });
      const cancel = [...node.querySelectorAll<HTMLButtonElement>("footer button")]
        .find((el) => (el.textContent ?? "").trim() === "取消");
      const commit = [...node.querySelectorAll<HTMLButtonElement>("footer button")]
        .find((el) => (el.textContent ?? "").trim() === "写入云盘");
      return {
        checkboxes,
        badges,
        footer: cancel && commit
          ? { cancel: cancel.getBoundingClientRect().height, commit: commit.getBoundingClientRect().height }
          : null,
      };
    });

    expect(metrics.checkboxes.length).toBeGreaterThan(0);
    for (const checkbox of metrics.checkboxes) {
      expect(checkbox.delta, `checkbox "${checkbox.label}" box/label centre delta`).toBeLessThanOrEqual(1.5);
    }
    expect(metrics.badges.length).toBeGreaterThan(0);
    for (const badge of metrics.badges) {
      expect(Math.abs(badge.height - 24), "status pill is a compact 24 px badge").toBeLessThanOrEqual(0.5);
      expect(badge.below, "status line stands under the title").toBeGreaterThanOrEqual(0);
      expect(badge.indentDelta, "status line starts at the title text").toBeLessThanOrEqual(1);
    }
    expect(metrics.footer, "footer has 取消 and 写入云盘").not.toBeNull();
    expect(Math.abs(metrics.footer!.cancel - metrics.footer!.commit), "equal footer button heights")
      .toBeLessThanOrEqual(0.5);

    // SCT-3: the card of the page 刮削 keeps the same two rules.
    await panel.getByRole("button", { name: "取消" }).click();
    await page.getByRole("button", { name: "刮削全部未刮削", exact: true }).click();
    await confirmScrapeOptions(page);
    await openScrapePage(page);
    const card = page.getByRole("region", { name: "查找进度" });
    await expect(card.getByText("查找完成 6 / 6", { exact: true })).toBeVisible();
    const deltas = await card.locator(".mp-checkbox").evaluateAll((nodes) => nodes.map((node) => {
      const [box, label] = [".mp-checkbox-box", ".mp-checkbox-label"].map((part) => node.querySelector(part)!.getBoundingClientRect());
      return Math.abs(box!.top + box!.height / 2 - label!.top - label!.height / 2);
    }));
    expect(deltas.length).toBe(2);
    for (const delta of deltas) expect(delta, "card checkbox box/label centre delta").toBeLessThanOrEqual(1.5);
    const [discard, commit] = await Promise.all([
      card.getByRole("button", { name: "放弃结果", exact: true }).boundingBox(),
      card.getByRole("button", { name: /^写入云盘（\d+）$/ }).boundingBox(),
    ]);
    expect(Math.abs(discard!.height - commit!.height), "equal card button heights").toBeLessThanOrEqual(0.5);
  });
}
