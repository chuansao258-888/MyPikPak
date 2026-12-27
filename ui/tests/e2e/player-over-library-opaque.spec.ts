import fs from "node:fs";
import path from "node:path";
import { expect, test, type Page } from "@playwright/test";
import { openLibraryImport } from "./helpers/library";

const SHOTS_DIR = path.resolve(import.meta.dirname, "../../../.shots/wave-e");

function colorAlpha(color: string): number {
  const match = color.match(/rgba?\(([^)]+)\)/);
  if (!match) throw new Error(`Cannot parse color: ${color}`);
  const parts = match[1]!.split(",").map((part) => Number(part.trim()));
  return parts.length >= 4 ? parts[3]! : 1;
}

async function openLibraryWorkPage(page: Page, width: number): Promise<void> {
  await page.setViewportSize({ width, height: width === 980 ? 720 : 900 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("/?scenario=library&chrome=hidden&delayMs=0", { timeout: 15_000 });
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await page.getByRole("button", { name: "影库", exact: true }).click();
  await expect(page.getByRole("heading", { name: "影库", exact: true })).toBeVisible();
  await openLibraryImport(page, width);
  const dialog = page.getByRole("dialog", { name: "导入到影库" });
  await expect(dialog).toBeVisible();
  await dialog.getByRole("button", { name: "选择 影库示例 A" }).click();
  await dialog.getByRole("button", { name: "选择 影库示例 B" }).click();
  await dialog.getByRole("button", { name: "导入", exact: true }).click();
  await expect(page.locator(".mp-work-poster-card").first()).toBeVisible();

  const panel = page.getByTestId("library-content-panel");
  await panel.evaluate((node) => { node.scrollTop = node.scrollHeight; });
  await page.waitForTimeout(400);
  const card = page.locator('.mp-work-poster-card[data-work-id="lib-work-01"]');
  await card.scrollIntoViewIfNeeded();
  await page.waitForTimeout(200);
  await card.locator(".mp-work-poster-title").dblclick();
  await expect(page.locator(".mp-library-sticky").getByRole("navigation", { name: "面包屑" })).toBeVisible();
}

async function mountPlayerOverWorkspace(page: Page, scenario: string) {
  await page.evaluate((scenarioName) => {
    document.getElementById("wave-e-player-frame")?.remove();
    const frame = document.createElement("iframe");
    frame.id = "wave-e-player-frame";
    frame.src = `/viewer.html?scenario=${scenarioName}`;
    frame.style.cssText =
      "position:fixed;inset:0;width:100vw;height:100vh;border:0;z-index:50;background:transparent;";
    frame.setAttribute("allowtransparency", "true");
    document.body.appendChild(frame);
  }, scenario);
  await page.waitForFunction(
    () => {
      const frame = document.getElementById("wave-e-player-frame") as HTMLIFrameElement | null;
      return Boolean(frame?.contentDocument?.querySelector(".mp-player-root[data-video-transparent]"));
    },
    undefined,
    { timeout: 15_000 },
  );
  // The standalone viewer preview paints its own gradient stage; remove it so
  // transparency shows the Library work page behind the player window.
  await page.evaluate(() => {
    const frame = document.getElementById("wave-e-player-frame") as HTMLIFrameElement | null;
    frame?.contentDocument?.querySelector(".mp-preview-player-stage-bg")?.remove();
  });
  return page.frameLocator("#wave-e-player-frame");
}

test("player over a Library work page is opaque when failed or loading and transparent while playing", async ({ page }) => {
  fs.mkdirSync(SHOTS_DIR, { recursive: true });
  const errors: string[] = [];
  page.on("pageerror", (error) => errors.push(error.message));

  for (const width of [1440, 980]) {
    await openLibraryWorkPage(page, width);

    // FB-11: failed paints the opaque media surface (alpha 1).
    const failedFrame = await mountPlayerOverWorkspace(page, "player-link-expired");
    const failedRoot = failedFrame.locator(".mp-player-root");
    await expect(failedRoot).toHaveAttribute("data-video-transparent", "false");
    expect(colorAlpha(await failedRoot.evaluate((el) => getComputedStyle(el).backgroundColor))).toBe(1);
    expect(
      colorAlpha(await failedFrame.locator(".mp-player-stage").evaluate((el) => getComputedStyle(el).backgroundColor)),
    ).toBe(1);
    await page.screenshot({ path: path.join(SHOTS_DIR, `player-over-library-failed-${width}.png`) });

    // FB-11: loading paints the opaque media surface (alpha 1).
    const loadingFrame = await mountPlayerOverWorkspace(page, "player-loading");
    const loadingRoot = loadingFrame.locator(".mp-player-root");
    await expect(loadingRoot).toHaveAttribute("data-video-transparent", "false");
    expect(colorAlpha(await loadingRoot.evaluate((el) => getComputedStyle(el).backgroundColor))).toBe(1);
    await page.screenshot({ path: path.join(SHOTS_DIR, `player-over-library-loading-${width}.png`) });

    // GATE-E1: playing punches through (transparent stage), m8b-player.spec.ts stays green.
    const playingFrame = await mountPlayerOverWorkspace(page, "player-landscape-playing");
    const playingRoot = playingFrame.locator(".mp-player-root");
    await expect(playingRoot).toHaveAttribute("data-video-transparent", "true");
    expect(colorAlpha(await playingRoot.evaluate((el) => getComputedStyle(el).backgroundColor))).toBe(0);
    expect(
      colorAlpha(await playingFrame.locator(".mp-player-stage").evaluate((el) => getComputedStyle(el).backgroundColor)),
    ).toBe(0);
    await page.screenshot({ path: path.join(SHOTS_DIR, `player-over-library-playing-${width}.png`) });
  }
  expect(errors).toEqual([]);
});
