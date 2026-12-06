import { expect, test } from "@playwright/test";
import { mkdir, writeFile } from "node:fs/promises";
import path from "node:path";

const shotsRoot = path.resolve(import.meta.dirname, "../../../.shots");
const capturePhase = process.env.FX_BUG_CAPTURE_PHASE === "after" ? "after" : "before";
const delays = [150, 400, 800];
const viewports = [{ width: 1440, height: 900 }, { width: 980, height: 900 }];
const clickIntervals = [40, 60, 80, 120, 40, 80, 60, 120];

for (const delayMs of delays) {
  for (const viewport of viewports) {
    test(`FX-BUG-1 delayed sidebar switching has no round light orb at ${viewport.width}px (${delayMs}ms)`, async ({ page }) => {
      await page.setViewportSize(viewport);
      await page.goto(`/?scenario=m7b&chrome=hidden&delayMs=${delayMs}`);
      await page.getByRole("button", { name: "使用 Google 登录" }).click();
      await expect(page.locator(".mp-sidebar .mp-nav-list .mp-nav-item").first()).toBeVisible();

      const shotDir = path.join(shotsRoot, `fx-bug-1-spinner-${capturePhase}`, String(delayMs), String(viewport.width));
      await mkdir(shotDir, { recursive: true });
      const positions = await page.locator(".mp-sidebar .mp-nav-list .mp-nav-item").evaluateAll((buttons) => buttons.map((button) => {
        const rect = button.getBoundingClientRect();
        return { x: rect.x + rect.width / 2, y: rect.y + rect.height / 2 };
      }));
      expect(positions.length).toBeGreaterThanOrEqual(6);

      await page.evaluate(() => {
        type Rect = { x: number; y: number; width: number; height: number };
        type OrbSample = {
          time: number;
          bubble: Rect | null;
          bubbleInPageSlot: boolean;
          spinners: Array<{ rect: Rect; className: string; parentClassName: string; color: string; background: string }>;
          loading: Array<{ rect: Rect; className: string; title: string }>;
          topLeft: Array<{ rect: Rect; selector: string; borderRadius: string; background: string; backgroundImage: string; color: string }>;
          roundLight: Array<{ rect: Rect; selector: string; borderRadius: string; background: string; backgroundImage: string; color: string }>;
        };
        const samples: OrbSample[] = [];
        const rectOf = (element: Element): Rect => {
          const rect = element.getBoundingClientRect();
          return { x: rect.x, y: rect.y, width: rect.width, height: rect.height };
        };
        const frame = () => {
          const spinners = Array.from(document.querySelectorAll<HTMLElement>(".mp-spinner"), (element) => {
            const style = getComputedStyle(element);
            return {
              rect: rectOf(element), className: element.className,
              parentClassName: (element.parentElement as HTMLElement | null)?.className ?? "",
              color: style.color, background: style.backgroundColor,
            };
          });
          const loading = Array.from(document.querySelectorAll<HTMLElement>(".mp-files-loading-placeholder, .mp-empty-state"), (element) => ({
            rect: rectOf(element), className: element.className,
            title: element.querySelector("h2")?.textContent?.trim() ?? "",
          }));
          const topLeft: OrbSample["topLeft"] = [];
          const roundLight: OrbSample["roundLight"] = [];
          for (const element of document.body.querySelectorAll<HTMLElement>("*")) {
            const rect = element.getBoundingClientRect();
            if (rect.x >= 64 || rect.y >= 64 || rect.width <= 0 || rect.height <= 0) continue;
            const style = getComputedStyle(element);
            const record = {
              rect: { x: rect.x, y: rect.y, width: rect.width, height: rect.height },
              selector: `${element.tagName.toLowerCase()}${element.className && typeof element.className === "string" ? `.${element.className.trim().replace(/\s+/g, ".")}` : ""}`,
              borderRadius: style.borderRadius,
              background: style.backgroundColor,
              backgroundImage: style.backgroundImage,
              color: style.color,
            };
            if (rect.width <= 128 && rect.height <= 128) topLeft.push(record);
            const round = style.borderRadius.includes("50%")
              || (rect.width > 0 && rect.height > 0 && Math.min(rect.width, rect.height) <= 2 * parseFloat(style.borderTopLeftRadius || "0"));
            const light = /rgba?\(\s*(2[2-5]\d|255)\s*,\s*(2[2-5]\d|255)\s*,\s*(2[2-5]\d|255)(?:\s*,\s*(0\.[4-9]\d*|1)\s*)?\)/.test(style.backgroundColor)
              || /rgba?\(\s*255\s*,\s*255\s*,\s*255\s*,\s*(0\.[4-9]\d*|1)\s*\)/.test(style.backgroundImage)
              || /rgba?\(\s*255\s*,\s*255\s*,\s*255\s*,\s*(0\.[4-9]\d*|1)\s*\)/.test(style.boxShadow);
            if (round && light && rect.width <= 128 && rect.height <= 128) roundLight.push(record);
          }
          const bubble = document.querySelector<HTMLElement>(".mp-bubble-ball");
          samples.push({
            time: performance.now(),
            bubble: bubble ? rectOf(bubble) : null,
            bubbleInPageSlot: Boolean(bubble?.closest(".mp-page-slot")),
            spinners, loading, topLeft, roundLight,
          });
          (window as Window & { __fxOrbSamples?: OrbSample[]; __fxOrbRaf?: number }).__fxOrbSamples = samples;
          (window as Window & { __fxOrbRaf?: number }).__fxOrbRaf = requestAnimationFrame(frame);
        };
        frame();
      });

      const frames: Buffer[] = [];
      let capturing = true;
      const captureFrames = async () => {
        let frame = 0;
        while (capturing) {
          frames.push(await page.screenshot({
            path: path.join(shotDir, `${String(frame++).padStart(3, "0")}.png`),
            clip: { x: 0, y: 0, width: 64, height: 64 },
          }));
          await page.waitForTimeout(16);
        }
      };
      const captureTask = captureFrames();
      for (let click = 0; click < clickIntervals.length; click += 1) {
        const target = positions[click % positions.length]!;
        await page.mouse.click(target.x, target.y);
        await page.waitForTimeout(clickIntervals[click]!);
      }
      await page.waitForTimeout(300);
      capturing = false;
      await captureTask;
      await page.screenshot({ path: path.join(shotDir, "full-final.png") });

      const samples = await page.evaluate(() => {
        const currentWindow = window as Window & { __fxOrbSamples?: unknown[]; __fxOrbRaf?: number };
        if (currentWindow.__fxOrbRaf !== undefined) cancelAnimationFrame(currentWindow.__fxOrbRaf);
        return currentWindow.__fxOrbSamples ?? [];
      });
      await writeFile(path.join(shotDir, "samples.json"), JSON.stringify(samples, null, 2));
      expect(frames.length).toBeGreaterThanOrEqual(5);
      expect(samples.length, "sample round elements on every animation frame").toBeGreaterThan(20);
      const topLeftSpinners = samples.flatMap((sample) => (sample as { spinners: Array<{ rect: { x: number; y: number } }> }).spinners)
        .filter(({ rect }) => rect.x < 64 && rect.y < 64);
      const topLeftRoundLight = samples.flatMap((sample) => (sample as { roundLight: Array<{ rect: { x: number; y: number }; selector: string }> }).roundLight)
        .filter(({ rect }) => rect.x < 64 && rect.y < 64);
      const topLeftBubbles = samples.filter((sample) => {
        const rect = (sample as { bubble: { x: number; y: number } | null }).bubble;
        return rect !== null && rect.x < 64 && rect.y < 64;
      });
      expect(topLeftSpinners, "spinner must not render in the top-left 64x64").toEqual([]);
      expect(topLeftRoundLight, "no light circular element may render in the top-left 64x64").toEqual([]);
      expect(topLeftBubbles, "floating bubble must not render in the top-left 64x64").toEqual([]);
      expect(samples.filter((sample) => (sample as { bubbleInPageSlot: boolean }).bubbleInPageSlot).length,
        "floating bubble must not inherit the page transition transform").toBe(0);
    });
  }
}
