import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { expect, it } from "vitest";
import { UI_ROOT } from "./guard-helpers";

it("trf_r2 row files do not render ellipsis icons or more labels", () => {
  for (const file of ["src/features/transfers/components/transferRowActions.tsx", "src/features/transfers/components/FolderJobRow.tsx", "src/features/transfers/TransfersPage.tsx", "src/features/cloud-downloads/CloudTasksPage.tsx"]) {
    const source = readFileSync(resolve(UI_ROOT, file), "utf8");
    expect(source, file).not.toMatch(/<Icon\s+name\s*=\s*["']ellipsis["']/);
    expect(source, file).not.toMatch(/(?:label\s*=\s*["']更多|labels\.moreAction)/);
  }
});
