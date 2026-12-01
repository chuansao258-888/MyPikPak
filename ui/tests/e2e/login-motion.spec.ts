import { expect, test } from "@playwright/test";

test("entrance reaches idle and card ends at identity transform", async ({ page }) => {
  await page.goto("/?scenario=normal&chrome=hidden&delayMs=0");
  await expect(page.locator('[data-login-motion="idle"]')).toBeVisible();
  expect(await page.locator(".mp-login-card").evaluate(el => getComputedStyle(el).transform)).toBe("none");
});

test("subpage switch animates height without layout jump", async ({ page }) => {
  await page.goto("/?scenario=normal&chrome=hidden&delayMs=0");
  await expect(page.locator('[data-login-motion="idle"]')).toBeVisible();
  const card = page.locator(".mp-login-card");
  const before = await card.evaluate(el => el.getBoundingClientRect().height);
  await page.getByRole("button", { name: "手机", exact: true }).click();
  const result = await card.evaluate(el => {
    const animation = el.getAnimations().find(a => (a.effect as KeyframeEffect).getKeyframes().some(k => k.height));
    if (!animation) return null;
    animation.pause(); animation.currentTime = 0;
    return { height: el.getBoundingClientRect().height, duration: animation.effect?.getTiming().duration };
  });
  expect(result).not.toBeNull();
  expect(result!.height).toBeCloseTo(before, 0);
  expect(result!.duration).toBe(220);
});

test("reduced motion has no transform animation", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("/?scenario=normal&chrome=hidden&delayMs=0");
  const card = page.locator(".mp-login-card");
  await expect(card).toBeVisible();
  const frames = await card.evaluate(el => el.getAnimations().flatMap(a => (a.effect as KeyframeEffect).getKeyframes()));
  expect(frames.every(frame => frame.transform === undefined)).toBe(true);
});

test("UI-L3 qr page reserves final geometry on first paint", async ({ page }) => {
  // Reduced motion removes only the 220ms height morph, so the two samples
  // compare the reserved loading layout against the qr_ready layout directly.
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("/?scenario=normal&chrome=hidden&delayMs=0");
  await expect(page.locator('[data-login-motion="idle"]')).toBeVisible();
  await page.getByRole("button", { name: "扫码", exact: true }).click();
  await page.waitForTimeout(60);
  const card = page.locator(".mp-login-card");
  const loading = await card.boundingBox();
  expect(loading).not.toBeNull();
  await expect(card.locator(".mp-login-qr-svg svg")).toBeVisible();
  const ready = await card.boundingBox();
  expect(ready).not.toBeNull();
  expect(Math.abs(ready!.height - loading!.height)).toBeLessThanOrEqual(2);
});

test("M-13a qr arrival crossfades without scale", async ({ page }) => {
  await page.goto("/?scenario=normal&chrome=hidden&delayMs=0");
  await expect(page.locator('[data-login-motion="idle"]')).toBeVisible();
  await page.getByRole("button", { name: "扫码", exact: true }).click();
  const svg = page.locator(".mp-login-qr-svg");
  await expect(svg).toBeVisible();
  expect(await svg.evaluate(el => getComputedStyle(el).animationName)).toBe("login-qr-fade");
  expect(await svg.evaluate(el => getComputedStyle(el).transform)).toBe("none");
  const keyframes = await page.evaluate(() => {
    for (const sheet of Array.from(document.styleSheets)) {
      let rules: CSSRuleList;
      try { rules = sheet.cssRules; } catch { continue; }
      for (const rule of Array.from(rules)) {
        if (rule instanceof CSSKeyframesRule && rule.name === "login-qr-fade") return rule.cssText;
      }
    }
    return null;
  });
  expect(keyframes).not.toBeNull();
  expect(keyframes!.toLowerCase()).not.toContain("transform");
});
