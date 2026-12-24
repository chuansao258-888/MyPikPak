import { expect, type Page } from "@playwright/test";

/** Inner widths of the header sweep: 980..1500 in steps of 20, plus 1426 (the default 1440 window minus its frame). */
export const SWEEP_WIDTHS = [...Array.from({ length: 27 }, (_, index) => 980 + index * 20), 1426].sort((a, b) => a - b);

/** What a user would notice in the visible title row: parts that overlap or leave the row, and controls whose centre does not react. */
export async function headerDefects(page: Page): Promise<string[]> {
  return page.evaluate(async () => {
    // Two frames: the resize observers run after layout, the reaction paints in the next frame.
    await new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)));
    const shown = (node: Element) => { const box = node.getBoundingClientRect(); return box.width > 0 && box.height > 0; };
    const row = [...document.querySelectorAll(".mp-content-title-row")].find(shown);
    if (!row) return ["no title row"];
    const name = (node: Element) => node.getAttribute("aria-label") ?? (node.textContent?.trim() || node.className);
    const defects: string[] = [];
    const parts = [
      ...row.querySelectorAll(".mp-page-title, .mp-page-header-trailing > *"),
      ...[...row.children].filter((node) => !node.classList.contains("mp-content-title-group")),
    ].filter(shown).map((node) => ({ name: name(node), box: node.getBoundingClientRect() })).sort((a, b) => a.box.left - b.box.left);
    const edge = row.getBoundingClientRect();
    parts.forEach((part, index) => {
      const next = parts[index + 1];
      if (next && part.box.right > next.box.left + 0.5) defects.push(`${part.name} overlaps ${next.name}`);
      if (part.box.right > edge.right + 0.5) defects.push(`${part.name} leaves the row`);
    });
    for (const control of [...row.querySelectorAll("button, input")].filter(shown)) {
      const box = control.getBoundingClientRect();
      const hit = document.elementFromPoint(box.left + box.width / 2, box.top + box.height / 2);
      if (!hit || !(control.contains(hit) || hit.contains(control) && hit.matches("label"))) {
        defects.push(`the centre of ${name(control)} hits ${hit ? hit.className || hit.tagName : "nothing"}`);
      }
    }
    return defects;
  });
}

/** Sweeps the window width and returns `width: defect` lines; an empty list means every width is fine. */
export async function sweepHeader(page: Page): Promise<string[]> {
  const found: string[] = [];
  for (const width of SWEEP_WIDTHS) {
    await page.setViewportSize({ width, height: 900 });
    found.push(...(await headerDefects(page)).map((defect) => `${width}: ${defect}`));
  }
  return found;
}

export async function expectCleanSweep(page: Page, state: string) {
  expect(await sweepHeader(page), state).toEqual([]);
}
