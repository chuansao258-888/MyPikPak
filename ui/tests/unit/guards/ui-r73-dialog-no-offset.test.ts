import { describe, expect, it } from "vitest";
import {
  SRC_ROOT,
  collectPanelClasses,
  readSources,
  scanPanelOffsets,
  walkFiles,
  type SourceMap,
} from "./guard-helpers";

// UI-R73a guard: dialogs open centred. No CSS rule whose selector lands on the dialog
// panel itself (`.mp-dialog-panel` or a variant class collected from Dialog/native-dialog
// className usage) may set left, right, margin-left, margin-right, translate, or
// transform: translate*(…). Open-animation keyframes are exempt; descendant-content
// rules (last compound targets a child) are not panel offsets.

function cssSources(): SourceMap {
  return readSources(SRC_ROOT, walkFiles(SRC_ROOT, [".css"]));
}

function tsxSources(): SourceMap {
  return readSources(SRC_ROOT, walkFiles(SRC_ROOT, [".tsx", ".ts"]));
}

describe("ui_r73_dialog_no_offset", () => {
  it("bites on every banned offset form and exempts keyframes and descendant rules", () => {
    const panelClasses = new Set(["mp-dialog-panel", "mp-share-details", "mp-confirm-dialog--"]);
    const sample: SourceMap = new Map([
      ["bad.css", `
.mp-dialog-panel { left: 126px; }
.mp-share-details { right: 10px; margin-left: 4px; }
.mp-dialog-mask .mp-confirm-dialog--delete_selected { margin-right: 8px; }
.mp-dialog-panel { transform: translateX(-50%); translate: 20px; }
@media (max-width: 1000px) { .mp-share-details { left: 0; } }
`],
      ["ok.css", `
@keyframes mp-dialog-open { from { transform: translateY(10px) scale(.94); } to { transform: none; } }
.mp-dialog-panel { animation: mp-dialog-open 220ms; padding-inline: 24px; }
.mp-share-details .mp-share-body { padding-inline: 28px 48px; }
.mp-share-details .mp-dialog-header { left: 20px; }
.mp-dialog-panel { margin: 0; }
`],
    ]);
    const violations = scanPanelOffsets(sample, panelClasses);
    expect(violations.map((v) => `${v.file}:${v.selector}:${v.prop}`)).toEqual([
      "bad.css:.mp-dialog-panel:left",
      "bad.css:.mp-share-details:right",
      "bad.css:.mp-share-details:margin-left",
      "bad.css:.mp-dialog-mask .mp-confirm-dialog--delete_selected:margin-right",
      "bad.css:.mp-dialog-panel:transform",
      "bad.css:.mp-dialog-panel:translate",
      "bad.css:.mp-share-details:left",
    ]);
    // rotate()/scale() transforms and vertical-only animation transforms stay legal;
    // translateX inside transform is banned.
    expect(scanPanelOffsets(new Map([["x.css", ".mp-dialog-panel { transform: scale(.94) rotate(2deg); }"]]), panelClasses)).toEqual([]);
  });

  it("repository CSS keeps every dialog panel centred", () => {
    const panelClasses = collectPanelClasses(tsxSources());
    expect(panelClasses.has("mp-dialog-panel")).toBe(true);
    expect(panelClasses.has("mp-share-details")).toBe(true);
    expect(scanPanelOffsets(cssSources(), panelClasses)).toEqual([]);
  });
});
