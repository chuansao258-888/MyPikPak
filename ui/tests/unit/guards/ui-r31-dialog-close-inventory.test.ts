import fs from "node:fs";
import path from "node:path";
import { describe, expect, it } from "vitest";
import { SRC_ROOT, detectCloseInstances, readSources, walkFiles, type CloseInstance, type SourceMap } from "./guard-helpers";

// UI-R31 / UI-R73a guard: dialog close policy is frozen per instance. Every dialog that
// renders a header ✕ (shared <Dialog title=…> or a native <dialog> with .mp-detail-close)
// must appear in ui-r31-close-inventory.json; an ✕ outside the inventory fails, and an
// inventoried ✕ that disappeared also fails. §2.5 instances carry their plan-§2.5 ruling;
// dialogs added after UI-R31 are baseline-frozen and only ever allowed to lose the ✕.
// Regenerate: UI_GUARDS_UPDATE=1 npx vitest run tests/unit/guards/ui-r31-dialog-close-inventory.test.ts

const INVENTORY_PATH = path.join(import.meta.dirname, "ui-r31-close-inventory.json");

interface InventoryEntry {
  file: string;
  instance: string;
  close: string;
  via: CloseInstance["via"];
  ruling: string;
}

function keyOf(entry: { file: string; instance: string }): string {
  return `${entry.file}#${entry.instance}`;
}

function evaluate(sources: SourceMap, inventory: readonly InventoryEntry[]): string[] {
  const detected = new Map(detectCloseInstances(sources).map((i) => [keyOf(i), i]));
  const listed = new Map(inventory.map((e) => [keyOf(e), e]));
  const errors: string[] = [];
  for (const [key, entry] of detected) {
    if (!listed.has(key)) errors.push(`dialog ✕ outside inventory: ${key} (${entry.via}, line ${entry.line})`);
    else if (listed.get(key)!.via !== entry.via) errors.push(`inventory via mismatch for ${key}`);
  }
  for (const key of listed.keys()) {
    if (!detected.has(key)) errors.push(`inventoried dialog ✕ no longer present: ${key}`);
  }
  for (const entry of inventory) {
    if (!entry.close || !entry.ruling) errors.push(`inventory entry ${keyOf(entry)} lacks close/ruling`);
  }
  return errors.sort();
}

function baselineSources(): SourceMap {
  return readSources(SRC_ROOT, walkFiles(SRC_ROOT, [".tsx"]));
}

function loadInventory(): InventoryEntry[] {
  return JSON.parse(fs.readFileSync(INVENTORY_PATH, "utf8")) as InventoryEntry[];
}

describe("ui_r31_dialog_close_inventory", () => {
  it("bites on an unlisted ✕ dialog and on a stale inventory entry", () => {
    const sample: SourceMap = new Map([
      ["src/features/x/FakeDialog.tsx", `
export function FakeDialog() {
  return <Dialog open title={<h2 id="fake-title">Fake</h2>} labelledBy="fake-title" onClose={() => {}}>
    <p>body</p>
  </Dialog>;
}
`],
      ["src/features/x/NativeDialog.tsx", `
export function NativeDialog() {
  return <dialog className="mp-dialog mp-native">
    <button className="mp-detail-close" aria-label="关闭">×</button>
  </dialog>;
}
`],
      // No title prop: shared Dialog renders no header and no ✕; must not be detected.
      ["src/features/x/PlainConfirm.tsx", `
export function PlainConfirm() {
  return <Dialog open labelledBy="plain-title" onClose={() => {}}><p>no close</p></Dialog>;
}
`],
    ]);
    expect(detectCloseInstances(sample).map(keyOf).sort()).toEqual([
      "features/x/FakeDialog.tsx#FakeDialog",
      "features/x/NativeDialog.tsx#NativeDialog",
    ]);
    expect(evaluate(sample, [])).toEqual([
      "dialog ✕ outside inventory: features/x/FakeDialog.tsx#FakeDialog (Dialog title, line 3)",
      "dialog ✕ outside inventory: features/x/NativeDialog.tsx#NativeDialog (native close button, line 3)",
    ]);
    // Fully listed, except one entry whose ✕ is gone (stale) -> fails.
    expect(evaluate(sample, [
      { file: "features/x/FakeDialog.tsx", instance: "FakeDialog", close: "header ✕", via: "Dialog title", ruling: "r" },
      { file: "features/x/NativeDialog.tsx", instance: "NativeDialog", close: "header ✕", via: "native close button", ruling: "r" },
      { file: "features/x/Gone.tsx", instance: "Gone", close: "header ✕", via: "Dialog title", ruling: "r" },
    ])).toEqual(["inventoried dialog ✕ no longer present: features/x/Gone.tsx#Gone"]);
  });

  it("repository ✕ dialogs match the close inventory exactly (subtract-only)", () => {
    const sources = baselineSources();
    const inventory = loadInventory();
    if (process.env.UI_GUARDS_UPDATE === "1") {
      const existing = new Map(inventory.map((e) => [keyOf(e), e]));
      const next: InventoryEntry[] = detectCloseInstances(sources)
        .map((i) => existing.get(keyOf(i)) ?? {
          file: i.file,
          instance: i.instance,
          close: "header ✕",
          via: i.via,
          ruling: "outside §2.5 table; baseline 2026-12-10",
        })
        .sort((a, b) => keyOf(a).localeCompare(keyOf(b)));
      fs.writeFileSync(INVENTORY_PATH, `${JSON.stringify(next, null, 2)}\n`);
      return;
    }
    expect(evaluate(sources, inventory)).toEqual([]);
    expect(inventory.length).toBeGreaterThan(0);
  });
});
