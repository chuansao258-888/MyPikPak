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
