// LC-83: a text on one line may end in an ellipsis, but its letters are never cut at the lower edge (g, j, p, y).
import { expect, test } from "@playwright/test";
import { WORKSPACE_PAGES } from "./helpers/lc15-pages";

for (const width of [1440, 980]) {
  for (const { name, open } of WORKSPACE_PAGES) {
    test(`lc83_no_text_is_cut_at_its_lower_edge_on_${name}_at_${width}`, async ({ page }) => {
      await open(page, width);
      const cut = await page.evaluate(() => [...document.querySelectorAll<HTMLElement>("body *")].filter((element) => {
        const style = getComputedStyle(element);
        const ownText = [...element.childNodes].some((node) => node.nodeType === Node.TEXT_NODE && node.textContent!.trim() !== "");
        const { width: wide, height } = element.getBoundingClientRect();
        // A box of 1 px is text for screen readers only.
        return ownText && wide > 2 && height > 2 && style.whiteSpace === "nowrap" && /hidden|clip/.test(style.overflowY)
          && element.scrollHeight > element.clientHeight;
      }).map((element) => `${element.className}: ${element.scrollHeight} px of letters in ${element.clientHeight} px`));
      expect([...new Set(cut)]).toEqual([]);
    });
  }
}
