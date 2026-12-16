import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { expect, it } from "vitest";

const source = (path: string) => readFileSync(resolve(process.cwd(), path), "utf8");

it("ru_06_search_overlay_uses_filter_chips", () => {
  const overlay = source("src/features/search/components/SearchOverlay.tsx");
  // CONS-R16: chips have one component-defined size, so the overlay no longer passes size="sm".
  expect(overlay).toMatch(/<FilterChips\s+ariaLabel=/);
  expect(overlay).not.toMatch(/className="mp-search-chips"\s+role="group"/);
});

it("cr_01_rows_are_not_cards", () => {
  const styles = source("src/components/styles/components/file-list.css");
  const panel = styles.match(/\.mp-list-panel\s*\{([^}]*)\}/)?.[1] ?? "";
  const row = styles.match(/\.mp-list-header,\s*\.mp-file-row\s*\{([^}]*)\}/)?.[1] ?? "";
  expect(panel).toMatch(/border:\s*1px solid/);
  expect(panel).toMatch(/box-shadow:\s*none/);
  expect(row).not.toMatch(/border-radius|box-shadow/);
});
