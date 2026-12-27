// LC-83: a text on one line may end in an ellipsis, but its letters are never cut at the lower edge (g, j, p, y).
import { expect, test, type Page } from "@playwright/test";
import { WORKSPACE_PAGES } from "./helpers/lc15-pages";

/** The one-line texts of the page whose letters are cut by their own box or by a box around them. */
async function cutTexts(page: Page) {
  const cut = await page.evaluate(() => [...document.querySelectorAll<HTMLElement>("body *")].filter((element) => {
    const style = getComputedStyle(element);
    const ownText = [...element.childNodes].some((node) => node.nodeType === Node.TEXT_NODE && node.textContent!.trim() !== "");
    const { width: wide, height } = element.getBoundingClientRect();
    // A box of 1 px is text for screen readers only.
    return ownText && wide > 2 && height > 2 && style.whiteSpace === "nowrap" && /hidden|clip/.test(style.overflowY)
      && element.scrollHeight > element.clientHeight;
  }).map((element) => `${element.className}: ${element.scrollHeight} px of letters in ${element.clientHeight} px`));
  // The same for a box around the text: letters that begin inside it end inside it, unless it scrolls.
  const cutAround = await page.evaluate(() => [...document.querySelectorAll<HTMLElement>("body *")].flatMap((element) => {
    const text = [...element.childNodes].find((node) => node.nodeType === Node.TEXT_NODE && node.textContent!.trim() !== "");
    if (!text || getComputedStyle(element).whiteSpace !== "nowrap" || element.getBoundingClientRect().height <= 2) return [];
    const range = document.createRange();
    range.selectNodeContents(text);
    const letters = range.getBoundingClientRect();
    for (let box = element.parentElement; box && box !== document.body; box = box.parentElement) {
      const { overflowY } = getComputedStyle(box);
      if (/auto|scroll/.test(overflowY)) break;
      const edge = box.getBoundingClientRect().bottom;
      if (/hidden|clip/.test(overflowY) && letters.top < edge - 4 && letters.bottom > edge + 0.5) {
        return [`${element.className} in ${box.className}: ${(letters.bottom - edge).toFixed(1)} px below it`];
      }
    }
    return [];
  }));
  return [...new Set([...cut, ...cutAround])];
}

test("lc83_the_check_sees_a_text_that_is_cut", async ({ page }) => {
  const line = "margin: 0; font: 14px/12px sans-serif; white-space: nowrap;";
  await page.setContent(`<p class="own" style="${line} overflow: hidden">gjpy</p>
    <div class="around" style="overflow: hidden"><p class="inner" style="${line}">gjpy</p></div>
    <p class="whole" style="${line} overflow: clip visible">gjpy</p>`);
  const cut = await cutTexts(page);
  expect(cut).toHaveLength(2);
  expect(cut[0]).toContain("own: ");
  expect(cut[1]).toContain("inner in around: ");
});

for (const width of [1440, 980]) {
  for (const { name, open } of WORKSPACE_PAGES) {
    test(`lc83_no_text_is_cut_at_its_lower_edge_on_${name}_at_${width}`, async ({ page }) => {
      await open(page, width);
      expect(await cutTexts(page)).toEqual([]);
    });
  }
}
