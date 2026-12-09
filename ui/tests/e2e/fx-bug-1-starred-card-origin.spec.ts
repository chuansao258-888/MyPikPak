import { expect, test } from "@playwright/test";
import { mkdir, writeFile } from "node:fs/promises";
import path from "node:path";

const shotsRoot = path.resolve(import.meta.dirname, "../../../.shots");
const capturePhase = process.env.FX_BUG_CAPTURE_PHASE === "after" ? "after" : "before";

for (const width of [1440, 980]) {
  test(`FX-BUG-1 Starred facet never paints a card at the viewport origin (${width}px)`, async ({ page }) => {
    await page.setViewportSize({ width, height: 900 });
    await page.goto("/?scenario=m7b&chrome=hidden&delayMs=0&facetSnapshotImmediate=1&facetListDelayMs=400");
    await page.getByRole("button", { name: "使用 Google 登录" }).click();
    const navigation = page.getByRole("navigation", { name: "主导航" });
    await expect(navigation.getByRole("button", { name: "已加星标" })).toBeVisible();
    await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
    await page.waitForTimeout(100);

    const shotDir = path.join(shotsRoot, `fx-bug-1-starred-card-origin-${capturePhase}`, String(width));
    await mkdir(shotDir, { recursive: true });
    await page.evaluate(() => {
      type Rect = { x: number; y: number; width: number; height: number; right: number; bottom: number };
      type Sample = {
        time: number;
        cards: Array<{ rect: Rect; id: string; className: string }>;
        checks: Array<{ rect: Rect; cardId: string; opacity: string; background: string; border: string }>;
        topLeft: Array<{ rect: Rect; selector: string; background: string; borderRadius: string }>;
      };
      const samples: Sample[] = [];
      const rectOf = (element: Element): Rect => {
        const rect = element.getBoundingClientRect();
        return { x: rect.x, y: rect.y, width: rect.width, height: rect.height, right: rect.right, bottom: rect.bottom };
      };
      const overlapsOrigin = (rect: Rect) => rect.x < 60 && rect.y < 60 && rect.right > 0 && rect.bottom > 0;
      const frame = () => {
        const cards = Array.from(document.querySelectorAll<HTMLElement>(".mp-file-card"), (card) => ({
          rect: rectOf(card), id: card.dataset.entryId ?? "", className: card.className,
        }));
        const checks = Array.from(document.querySelectorAll<HTMLElement>(".mp-file-card .mp-select-circle"), (check) => {
          const style = getComputedStyle(check);
          return {
            rect: rectOf(check), cardId: check.closest<HTMLElement>(".mp-file-card")?.dataset.entryId ?? "",
            opacity: style.opacity, background: style.backgroundColor, border: style.border,
          };
        });
        const topLeft: Sample["topLeft"] = [];
        for (const element of document.body.querySelectorAll<HTMLElement>("*")) {
          const rect = rectOf(element);
          if (!overlapsOrigin(rect) || rect.width > 128 || rect.height > 128) continue;
          const style = getComputedStyle(element);
          topLeft.push({
            rect, selector: `${element.tagName.toLowerCase()}${typeof element.className === "string" && element.className ? `.${element.className.trim().replace(/\\s+/g, ".")}` : ""}`,
            background: style.backgroundColor, borderRadius: style.borderRadius,
          });
        }
        samples.push({ time: performance.now(), cards: cards.filter(({ rect }) => overlapsOrigin(rect)), checks: checks.filter(({ rect }) => overlapsOrigin(rect)), topLeft });
        const win = window as Window & { __fxCardOriginSamples?: Sample[]; __fxCardOriginRaf?: number };
        win.__fxCardOriginSamples = samples;
        win.__fxCardOriginRaf = requestAnimationFrame(frame);
      };
      frame();
    });

    let capturing = true;
    const captureTask = (async () => {
      let frame = 0;
      while (capturing) {
        await page.screenshot({ path: path.join(shotDir, `${String(frame++).padStart(3, "0")}.png`), clip: { x: 0, y: 0, width: 100, height: 100 } });
        await page.waitForTimeout(16);
      }
      await page.screenshot({ path: path.join(shotDir, "full-final.png") });
    })();

    const files = navigation.getByRole("button", { name: "全部文件", exact: true });
    const collections = navigation.getByRole("button", { name: "合集", exact: true });
    const starred = navigation.getByRole("button", { name: "已加星标", exact: true });
    for (let turn = 0; turn < 4; turn += 1) {
      await files.click();
      await page.waitForTimeout(60);
      await starred.click();
      await page.waitForTimeout(80);
      await collections.click();
      await page.waitForTimeout(60);
      await starred.click();
      await page.waitForTimeout(80);
    }
    await page.waitForTimeout(500);
    capturing = false;
    await captureTask;
    const samples = await page.evaluate(() => {
      const win = window as Window & { __fxCardOriginSamples?: unknown[]; __fxCardOriginRaf?: number };
      if (win.__fxCardOriginRaf !== undefined) cancelAnimationFrame(win.__fxCardOriginRaf);
      return win.__fxCardOriginSamples ?? [];
    });
    await writeFile(path.join(shotDir, "samples.json"), JSON.stringify(samples, null, 2));
    expect(samples.length, "sample each animation frame while changing pages").toBeGreaterThan(30);
    const offenders = samples.flatMap((sample, frame) => {
      const record = sample as { cards: unknown[]; checks: unknown[] };
      return [...record.cards.map((element) => ({ frame, type: "card", element })), ...record.checks.map((element) => ({ frame, type: "check", element }))];
    });
    expect(offenders.length, `card/check intersected the top-left during navigation; inspect ${path.join(shotDir, "samples.json")}`).toBe(0);
  });
}
