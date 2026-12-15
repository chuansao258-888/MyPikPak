import fs from "node:fs";
import path from "node:path";
import { describe, expect, it } from "vitest";
import { classNameTokens, parseOpeningTags, SRC_ROOT } from "./guard-helpers";

// LIB2-6 / R-LIB6: 导入… uses the Files 新建文件夹 control
// (`Button variant="secondary" className="mp-toolbar-action"` + plus icon),
// portaled into the shell toolbar only while 影库 is the active page; the header
// keeps no import pill. A compact window puts it in the header ··· menu.
function read(relative: string): string {
  return fs.readFileSync(path.join(SRC_ROOT, relative), "utf8");
}

describe("lib2_6 import_toolbar_action guard", () => {
  it("lib2_6_import_uses_toolbar_action", () => {
    const action = read("features/library/components/LibraryImportAction.tsx");
    expect(action).toContain("createPortal");
    expect(action).toContain("mp-toolbar-action");
    expect(action).toContain('name="plus"');
    // H0-N2: the full aria-label survives even though the visible label is long,
    // and the action grows to its content so the plus and label never clip.
    expect(action).toContain("mp-library-import-action");
    expect(action).toContain("aria-label={zhCN.library.import}");
    const overlays = read("components/styles/features/library-overlays.css");
    expect(overlays).toContain(".mp-toolbar .mp-toolbar-action.mp-library-import-action");
    expect(overlays).toMatch(/\.mp-toolbar \.mp-library-import-action svg \{[^}]*flex: none/);
    const buttons = parseOpeningTags(action, "Button").filter((tag) => classNameTokens(tag.attrs).includes("mp-toolbar-action"));
    expect(buttons).toHaveLength(1);
    expect(buttons[0]!.attrs).toContain('variant="secondary"');
    expect(action).toContain("if (!host || !active) return null");

    const page = read("features/library/LibraryPage.tsx");
    expect(page).toContain("<LibraryImportAction");
    expect(page).toContain("host={toolbarActionsHost}");
    expect(page).toContain("active={active && !compact && prefs.segment !== \"collections\"}");

    const header = read("features/library/components/LibraryHeader.tsx");
    expect(header).not.toContain("HeaderActionButton");
    expect(header).not.toContain("zhCN.library.import");
    // 刮削全部未刮削 stays in the header as the same small secondary weight.
    expect(header).toContain('variant="secondary"');
    expect(header).toContain("zhCN.library.scrape.all");

    // Compact: the import entry is a ··· menu item, not the toolbar.
    expect(page).toContain("compact && prefs.segment !== \"collections\"");
    expect(page).toContain("setDialogOpen(true)");
  });
});
