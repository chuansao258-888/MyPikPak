import { expect, test, type Page } from "@playwright/test";

// LC-127: what is opened for the first time looks like every other time. React holds a
// surface that suspends back for 300 ms, and a page that is mounted by an effect can
// leave an empty frame behind the press.

const LATE_FILES = ["CloudCreateDialog", "SettingsModal", "LibraryPage", "UploadConfirmDialog"];

async function signIn(page: Page, scenario: string) {
  const loaded = new Set<string>();
  page.on("requestfinished", (request) => loaded.add(request.url()));
  await page.goto(`/?scenario=${scenario}&chrome=hidden&delayMs=0`);
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await expect(page.getByRole("heading", { name: "全部文件", exact: true })).toBeVisible();
  // The code of the pages and dialogs is fetched while the app is idle.
  await expect.poll(() => LATE_FILES.filter((file) => ![...loaded].some((url) => url.includes(file)))).toEqual([]);
  await page.waitForLoadState("networkidle");
}

/** Notes the time from the press to the dialog, and every height the dialog has afterwards. */
async function watchDialog(page: Page) {
  await page.evaluate(() => {
    const view = window as Window & { __dialog?: { opened: number; heights: number[] } };
    view.__dialog = undefined;
    window.addEventListener("click", () => {
      const pressed = performance.now();
      const frame = () => {
        const dialog = document.querySelector<HTMLElement>('[role="dialog"]');
        if (dialog) {
          view.__dialog ??= { opened: performance.now() - pressed, heights: [] };
          if (view.__dialog.heights.at(-1) !== dialog.offsetHeight) view.__dialog.heights.push(dialog.offsetHeight);
        }
        if (performance.now() - pressed < 900) requestAnimationFrame(frame);
      };
      new MutationObserver((_, observer) => {
        if (!document.querySelector('[role="dialog"]')) return;
        view.__dialog ??= { opened: performance.now() - pressed, heights: [] };
        observer.disconnect();
      }).observe(document.body, { childList: true, subtree: true });
      requestAnimationFrame(frame);
    }, { capture: true, once: true });
  });
}

const DIALOGS = [
  { name: "ball", press: (page: Page) => page.getByRole("button", { name: /^云下载，\d+ 个活动任务$/ }) },
  { name: "cloud download", press: (page: Page) => page.getByRole("button", { name: "云下载", exact: true }) },
  { name: "settings", press: (page: Page) => page.getByRole("button", { name: "设置", exact: true }) },
  { name: "new folder", press: (page: Page) => page.getByRole("button", { name: "新建文件夹", exact: true }) },
];

for (const viewport of [{ width: 1440, height: 900 }, { width: 980, height: 720 }]) {
  for (const { name, press } of DIALOGS) {
    test(`lc127 the first press opens the dialog at once and in its size: ${name} ${viewport.width}`, async ({ page }) => {
      await page.setViewportSize(viewport);
      await signIn(page, name === "ball" ? "m5b" : "m7b");
      await watchDialog(page);
      await press(page).first().click();
      await expect(page.getByRole("dialog")).toBeVisible();
      await page.waitForTimeout(950);
      const seen = await page.evaluate(() => (window as Window & { __dialog?: { opened: number; heights: number[] } }).__dialog);
      expect(seen?.opened).toBeLessThan(250);
      expect(seen?.heights).toHaveLength(1);
    });
  }

  test(`lc127 no page of the sidebar starts empty ${viewport.width}`, async ({ page }) => {
    await page.setViewportSize(viewport);
    await signIn(page, "showcase");
    const entries = page.locator("nav button");
    const count = await entries.count();
    expect(count).toBeGreaterThan(6);
    const empty: Record<string, number> = {};
    for (let index = 1; index < count; index += 1) {
      const [label, frames] = await entries.nth(index).evaluate((button: HTMLElement) => new Promise<[string, number]>((resolve) => {
        let without = 0;
        const check = () => {
          const titled = [...document.querySelectorAll<HTMLElement>("h1")].some((title) => title.offsetParent && title.textContent?.trim());
          if (!titled) without += 1;
        };
        // Every change of the page is looked at, not every frame: whether an empty state is painted is a matter of luck.
        const observer = new MutationObserver(check);
        observer.observe(document.body, { childList: true, subtree: true, attributes: true, attributeFilter: ["style", "hidden", "class"] });
        window.setTimeout(() => { observer.disconnect(); check(); resolve([(button.textContent ?? "").trim(), without]); }, 500);
        button.click();
      }));
      if (frames > 0) empty[label] = frames;
    }
    expect(empty).toEqual({});
  });
}
