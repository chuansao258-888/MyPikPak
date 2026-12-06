import { expect, test } from "@playwright/test";
import { mkdir, writeFile } from "node:fs/promises";
import path from "node:path";

const shotsRoot = path.resolve(import.meta.dirname, "../../../.shots");
const capturePhase = process.env.FX_BUG_CAPTURE_PHASE === "after" ? "after" : "before";
const scenarios = ["m4-writes", "transfer-mixed"];
const viewports = [{ width: 1440, height: 900 }, { width: 980, height: 900 }];

for (const scenario of scenarios) {
  for (const viewport of viewports) {
    test(`FX-BUG-1 rapid sidebar clicks keep the transfer bubble out of the top-left (${scenario}, ${viewport.width}px)`, async ({ page }) => {
      await page.setViewportSize(viewport);
      await page.goto(`/?scenario=${scenario}&chrome=hidden&delayMs=0`);
      await page.getByRole("button", { name: "使用 Google 登录" }).click();
      const bubble = page.locator(".mp-bubble-ball");
      await expect(bubble).toBeVisible();
      if (scenario === "transfer-mixed") await expect(bubble.locator(".mp-bubble-badge")).toHaveText("1");

      const shotDir = path.join(shotsRoot, `fx-bug-1-transfer-${capturePhase}`, scenario, String(viewport.width));
      await mkdir(shotDir, { recursive: true });
      const items = page.locator(".mp-sidebar .mp-nav-list .mp-nav-item");
      const positions = await items.evaluateAll((buttons) => buttons.map((button) => {
        const rect = button.getBoundingClientRect();
        return { x: rect.x + rect.width / 2, y: rect.y + rect.height / 2 };
      }));
      expect(positions.length).toBeGreaterThanOrEqual(3);

      await page.evaluate(() => {
        const samples: Array<{
          time: number;
          viewport: { width: number; height: number; scrollY: number };
          bubble: { x: number; y: number; width: number; height: number } | null;
          anchor: { x: number; y: number; width: number; height: number } | null;
          inPageSlot: boolean;
          bubbleStyle: { position: string; left: string; right: string; bottom: string; transform: string } | null;
          topLeft: Array<{ selector: string; x: number; y: number; width: number; height: number; position: string; borderRadius: string }>;
        }> = [];
        const frame = () => {
          const bounds = (element: Element | null) => {
            if (!element) return null;
            const rect = element.getBoundingClientRect();
            return { x: rect.x, y: rect.y, width: rect.width, height: rect.height };
          };
          const candidates: Array<{ selector: string; x: number; y: number; width: number; height: number; position: string; borderRadius: string }> = [];
          for (const element of document.body.querySelectorAll<HTMLElement>("*")) {
            if (element.matches(".mp-bubble-ball, .mp-bubble-anchor")) continue;
            const rect = element.getBoundingClientRect();
            if (rect.x >= 64 || rect.y >= 64 || rect.width <= 0 || rect.height <= 0) continue;
            const style = getComputedStyle(element);
            candidates.push({
              selector: `${element.tagName.toLowerCase()}${typeof element.className === "string" && element.className ? `.${element.className.trim().replace(/\s+/g, ".")}` : ""}`,
              x: rect.x, y: rect.y, width: rect.width, height: rect.height,
              position: style.position, borderRadius: style.borderRadius,
            });
            if (candidates.length >= 80) break;
          }
          const ball = document.querySelector<HTMLElement>(".mp-bubble-ball");
          const ballStyle = ball ? getComputedStyle(ball) : null;
          samples.push({
            time: performance.now(),
            viewport: { width: window.innerWidth, height: window.innerHeight, scrollY: window.scrollY },
            bubble: bounds(ball),
            anchor: bounds(document.querySelector(".mp-bubble-anchor")),
            inPageSlot: Boolean(ball?.closest(".mp-page-slot")),
            bubbleStyle: ballStyle ? {
              position: ballStyle.position, left: ballStyle.left, right: ballStyle.right,
              bottom: ballStyle.bottom, transform: ballStyle.transform,
            } : null,
            topLeft: candidates,
          });
          (window as Window & { __fxBubbleSamples?: typeof samples; __fxBubbleRaf?: number }).__fxBubbleSamples = samples;
          (window as Window & { __fxBubbleRaf?: number }).__fxBubbleRaf = requestAnimationFrame(frame);
        };
        frame();
      });

      const frames: Buffer[] = [];
      let capturing = true;
      const captureFrames = async () => {
        let index = 0;
        while (capturing) {
          frames.push(await page.screenshot({
            path: path.join(shotDir, `${String(index++).padStart(3, "0")}.png`),
            clip: { x: 0, y: 0, width: 128, height: 128 },
          }));
          await page.waitForTimeout(16);
        }
      };
      const captureTask = captureFrames();
      for (let click = 0; click < 8; click += 1) {
        const target = positions[click % positions.length]!;
        await page.mouse.click(target.x, target.y);
        await page.waitForTimeout(48);
      }
      await page.waitForTimeout(250);
      capturing = false;
      await captureTask;
      await page.screenshot({ path: path.join(shotDir, "full-final.png") });

      const samples = await page.evaluate(() => {
        const currentWindow = window as Window & { __fxBubbleSamples?: unknown[]; __fxBubbleRaf?: number };
        if (currentWindow.__fxBubbleRaf !== undefined) cancelAnimationFrame(currentWindow.__fxBubbleRaf);
        return currentWindow.__fxBubbleSamples ?? [];
      });
      await writeFile(path.join(shotDir, "samples.json"), JSON.stringify(samples, null, 2));
      expect(frames.length).toBeGreaterThanOrEqual(4);
      expect(samples.length, "sample bubble and top-left elements every animation frame").toBeGreaterThan(20);
      const bubbleTopLeftSamples = samples.filter((sample) => {
        const bounds = (sample as { bubble: { x: number; y: number } | null }).bubble;
        return bounds !== null && bounds.x < 64 && bounds.y < 64;
      });
      expect(bubbleTopLeftSamples, "floating transfer bubble must never render in the top-left 64x64").toEqual([]);
      expect(samples.filter((sample) => (sample as { inPageSlot: boolean }).inPageSlot).length,
        "floating transfer bubble must not inherit the page transition transform").toBe(0);
    });
  }
}
