import fs from "node:fs";
import path from "node:path";
import { expect, it } from "vitest";
import { SRC_ROOT } from "./guard-helpers";

const read = (rel: string) => fs.readFileSync(path.join(SRC_ROOT, rel), "utf8");

it("UI-21 the focus ring uses the shared focus token and follows the rounded control", () => {
  const shell = read("components/styles/components/shell.css");
  expect(shell).toMatch(/button:focus-visible,\s*a:focus-visible,\s*\[tabindex\]:focus-visible\s*\{\s*outline: var\(--focus-ring\);/);
  const works = read("components/styles/components/works.css");
  expect(works).toContain(".mp-work-poster-card:focus-visible { outline: none; }");
  expect(works).toMatch(/\.mp-work-poster-card:focus-visible::before \{[^}]*border: var\(--focus-ring\);[^}]*border-radius: var\(--radius-9\)/);
  expect(read("features/collections/collections.css")).toMatch(/\.mp-collection-tree-item \{ border-radius: var\(--radius-control\); \}/);
});
