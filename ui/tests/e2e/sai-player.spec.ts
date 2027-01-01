import { expect, test, type Page } from "@playwright/test";

const SIZES = [{ width: 1440, height: 900 }, { width: 980, height: 720 }];

async function openPanel(page: Page, scenario: string) {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto(`/viewer.html?scenario=${scenario}`);
  await expect(page.getByRole("main", { name: "视频播放器" })).toBeVisible();
  await page.getByRole("button", { name: "字幕", exact: true }).click();
  await page.getByRole("button", { name: "AI 翻译", exact: true }).click();
  return page.getByRole("dialog", { name: "播放设置" });
}

/** The panel stands inside the window, above the bottom bar, and nothing in it is cut off. */
async function expectPanelInside(page: Page) {
  const report = await page.locator(".mp-player-popover--settings").evaluate((panel) => {
    const box = panel.getBoundingClientRect();
    const bar = document.querySelector(".mp-player-bottom-bar")!.getBoundingClientRect();
    const outside = [...panel.querySelectorAll<HTMLElement>("button, .mp-notice-card, .mp-player-ai-line, .mp-player-ai-note")]
      .filter((element) => {
        const own = element.getBoundingClientRect();
        return own.left < box.left || own.right > box.right + 0.5 || element.scrollWidth > element.clientWidth + 1;
      })
      .map((element) => element.textContent);
    return { left: box.left, top: box.top, right: box.right, bottom: box.bottom, bar: bar.top, width: innerWidth, outside };
  });
  expect(report.left).toBeGreaterThanOrEqual(0);
  expect(report.top).toBeGreaterThanOrEqual(0);
  expect(report.right).toBeLessThanOrEqual(report.width);
  expect(report.bottom).toBeLessThanOrEqual(report.bar);
  expect(report.outside).toEqual([]);
}

for (const size of SIZES) {
  test.describe(`SAI player ${size.width}`, () => {
    test.use({ viewport: size });

    for (const [scenario, text] of [
      ["player-ai-checking", "正在查找模型…"],
      ["player-ai-ready", "已检测到模型，不用下载"],
      ["player-ai-missing", "从现在的位置往后翻，看的同时继续。"],
      ["player-ai-downloading", "正在下载模型"],
      ["player-ai-download-failed", "下载中断，已下载的部分还在"],
      ["player-ai-running", "已翻译到 0:42:10"],
      ["player-ai-slow", "这台电脑没有 NVIDIA 显卡，听写会比较慢。"],
      ["player-ai-waiting", "等待中，稍后自动继续"],
      ["player-ai-uploading", "正在存到视频旁边…"],
      ["player-ai-done", "字幕已生成"],
      ["player-ai-stopped", "已停在 0:42:10，翻好的部分还在。"],
      ["player-ai-upload-failed", "字幕没能存到云盘"],
      ["player-ai-battery", "电量低于 30%，先接上电源"],
    ] as const) {
      test(`sai_r1_state_fits ${scenario}`, async ({ page }) => {
        const panel = await openPanel(page, scenario);
        await expect(panel.getByText(text)).toBeVisible();
        await expectPanelInside(page);
      });
    }

    test("sai_r1_languages_stand_in_one_low_line", async ({ page }) => {
      const panel = await openPanel(page, "player-ai-done");
      const boxes = panel.getByRole("combobox");
      await expect(boxes).toHaveCount(2);
      const fields = await boxes.evaluateAll((all) => all.map((element) => {
        const box = element.getBoundingClientRect();
        const label = document.querySelector(`label[for="${element.id}"]`)!.getBoundingClientRect();
        const value = element.querySelector<HTMLElement>(".mp-select-value")!;
        return { top: box.top, height: box.height, gap: box.left - label.right, cut: value.scrollWidth > value.clientWidth };
      }));
      expect(fields[1]!.top).toBe(fields[0]!.top);
      for (const field of fields) {
        expect(field.height).toBe(28);
        expect(field.gap).toBeLessThanOrEqual(8);
        expect(field.cut).toBe(false);
      }
    });

    for (const scenario of ["player-ai-upload-failed", "player-ai-battery", "player-ai-download-failed"]) {
      test(`sai_r6_notice_button_stands_at_the_right_edge ${scenario}`, async ({ page }) => {
        await openPanel(page, scenario);
        const gap = await page.locator(".mp-player-ai-notice").evaluate((notice) => {
          const style = getComputedStyle(notice);
          const inner = notice.getBoundingClientRect().right - parseFloat(style.paddingRight) - parseFloat(style.borderRightWidth);
          return Math.abs(inner - notice.querySelector("button")!.getBoundingClientRect().right);
        });
        expect(gap).toBeLessThanOrEqual(1);
      });
    }

    test("sai_r6_upload_bar_is_full", async ({ page }) => {
      const panel = await openPanel(page, "player-ai-uploading");
      await expect(panel.getByRole("progressbar", { name: "翻译进度" })).toHaveAttribute("aria-valuenow", "100");
    });

    test("sai_r1_only_the_list_scrolls", async ({ page }) => {
      const panel = await openPanel(page, "player-ai-done");
      await panel.getByRole("button", { name: "选择字幕" }).click();
      await expect(panel.getByRole("radio", { name: "简体中文（AI 翻译）" })).toBeChecked();
      const list = page.locator(".mp-player-subtitle-list");
      expect(await list.evaluate((element) => element.scrollHeight > element.clientHeight)).toBe(true);
      const tab = panel.getByRole("tab", { name: "字幕", exact: true });
      const before = await tab.boundingBox();
      await panel.getByRole("button", { name: "选择本地字幕" }).scrollIntoViewIfNeeded();
      expect(await list.evaluate((element) => element.scrollTop)).toBeGreaterThan(0);
      expect(await tab.boundingBox()).toEqual(before);
      await expectPanelInside(page);
    });

    test("sai_r2_ask_download_and_start", async ({ page }) => {
      const panel = await openPanel(page, "player-ai-missing");
      await panel.getByRole("button", { name: "开始翻译" }).click();
      const dialog = page.getByRole("dialog", { name: "下载翻译用的模型？" });
      await expect(dialog).toBeVisible();
      await expect(panel).toHaveCount(0);
      const box = (await dialog.boundingBox())!;
      expect(box.x).toBeGreaterThanOrEqual(0);
      expect(box.y).toBeGreaterThanOrEqual(0);
      expect(box.y + box.height).toBeLessThanOrEqual(size.height);
      const tops = await dialog.locator(".mp-dialog-footer button").evaluateAll((buttons) =>
        buttons.map((button) => button.getBoundingClientRect().top));
      expect(new Set(tops).size).toBe(1);
      expect(tops).toHaveLength(3);
      await dialog.getByRole("button", { name: /^下载/ }).click();
      await expect(dialog).toHaveCount(0);
      await expect(panel.getByText("正在下载模型")).toBeVisible();
      await expect(panel.getByText("已翻译到 0:04:18")).toBeVisible();
    });

    test("sai_r4_no_space_offers_another_place", async ({ page }) => {
      const panel = await openPanel(page, "player-ai-no-space");
      await panel.getByRole("button", { name: "开始翻译" }).click();
      const dialog = page.getByRole("dialog", { name: "下载翻译用的模型？" });
      await expect(dialog.getByText(/^空间不够，还差/)).toBeVisible();
      await dialog.getByRole("button", { name: "选择其他位置…" }).click();
      await expect(dialog.getByText(/存在 E:\\AI。/)).toBeVisible();
      await expect(dialog.getByRole("button", { name: /^下载/ })).toBeVisible();
    });

    test("sai_r2_escape_closes_the_dialog_and_not_the_player", async ({ page }) => {
      const panel = await openPanel(page, "player-ai-partly");
      await panel.getByRole("button", { name: "开始翻译" }).click();
      const dialog = page.getByRole("dialog", { name: "下载翻译用的模型？" });
      await expect(dialog.getByText("自选模型")).toBeVisible();
      await page.keyboard.press("Escape");
      await expect(dialog).toHaveCount(0);
      await expect(page.getByRole("main", { name: "视频播放器" })).toBeVisible();
    });

    test("sai_r11_refused_start_rolls_back", async ({ page }) => {
      const panel = await openPanel(page, "player-ai-start-refused");
      await panel.getByRole("button", { name: "开始翻译" }).click();
      await expect(panel.getByText("正在听写…")).toBeVisible();
      await expect(panel.getByText("没能开始翻译，请再试一次")).toBeVisible();
      await expect(panel.getByRole("button", { name: "开始翻译" })).toBeEnabled();
      await expectPanelInside(page);
    });
  });
}
