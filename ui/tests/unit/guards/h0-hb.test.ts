import fs from "node:fs";
import path from "node:path";
import { describe, expect, it } from "vitest";
import { SRC_ROOT } from "./guard-helpers";
import { zhCN } from "../../../src/locales/zh-CN";

function read(relative: string): string {
  return fs.readFileSync(path.join(SRC_ROOT, relative), "utf8");
}

const overlays = () => read("features/library/library-overlays.css");

describe("h0 review lane H-B guards", () => {
  it("h0_l02_menu_has_viewport_cap_and_scroll", () => {
    const menu = read("components/styles/components/menu.css");
    expect(menu).toContain("max-height: min(60vh, 420px)");
    expect(menu).toMatch(/\.mp-drive-menu\s*\{[^}]*overflow: auto/);
    // CONS-R16: the facet list's own cap sits with the menu surface, after the base rule.
    expect(menu).toMatch(/\.mp-drive-menu\.mp-library-facet-menu\s*\{[^}]*max-height: min\(60vh, 420px\)/);
  });

  it("h0_l08_toast_clears_the_ball_and_yields_to_overlays", () => {
    // FB-06 user 2026-12-19: the toast shares the selection-bar bottom-centre slot
    // (bottom: var(--space-46)), lifts to 108 px only while the bar stays open,
    // and to 104 px only when the floating ball was dragged off its default corner.
    const toast = read("components/styles/components/toast.css");
    expect(toast).toMatch(/\.mp-toast\s*\{[^}]*--mp-toast-bottom: var\(--space-46\)/);
    expect(toast).toMatch(/\.mp-shell:has\(\.mp-selection-bar\[data-open="true"\]\) \.mp-toast\s*\{[^}]*--mp-toast-bottom: 108px/);
    expect(toast).toMatch(/body:has\(\.mp-bubble-anchor\[data-dragged="true"\]\) \.mp-toast\s*\{[^}]*--mp-toast-bottom: 104px/);
    expect(toast).toMatch(/body:has\(\.mp-drive-menu\) \.mp-toast[^{]*\{[^}]*display: none/);
    expect(toast).toMatch(/body:has\(\.mp-scrape-dock\) \.mp-toast[^{]*\{[^}]*display: none/);
    // LUR2-6: the 写入未完成 card is capped at 560 px inside the work page's
    // right column, so the old 72 px floating-ball gutter is gone.
    expect(read("features/library/library.css")).toMatch(/\.mp-scrape-incomplete\s*\{[^}]*max-width: 560px/);
  });

  it("h0_l15_import_verbs_are_unique_per_action", () => {
    expect(zhCN.library.import).toBe("导入影库文件夹…");
    expect(zhCN.common.collectionsHeader.importAction(true)).toBe("加入片单…");
    expect(zhCN.common.collectionsHeader.importAction(false)).toBe("导入…");
    expect(zhCN.library.import).not.toBe(zhCN.common.collectionsHeader.importAction(true));
  });

  it("h0_l17_panel_shows_a_visible_scrollbar", () => {
    // UI-19: the scrape list uses the single shared scrollbar rule in shell.css.
    const shell = read("components/styles/components/shell.css");
    expect(shell).toMatch(/\n  \.mp-scrape-scroll,/);
    expect(shell, "the library scrolls in its own panel (UI-76)").toMatch(/\n  \.mp-library-panel,/);
    expect(overlays()).not.toMatch(/scrollbar-width|::-webkit-scrollbar/);
    const panel = read("features/library/components/ScrapePanel.tsx");
    expect(panel).toContain('className="mp-scrape-scroll"');
    // SCT D5: one work, so no list and no count of hidden rows; the page 刮削 has the list.
    expect(panel).not.toMatch(/useVirtualRows|mp-scrape-more/);
  });

  it("h0_l19_frame_placeholder_uses_the_card_tint", () => {
    const css = read("components/styles/components/works.css");
    expect(css).toMatch(/\.mp-work-poster\.mp-work-poster--frame\s*\{[^}]*background: var\(--tint-video\)/);
    expect(css).toMatch(/\.mp-work-poster--frame \.mp-work-frame-label\s*\{[^}]*var\(--surface-secondary-btn-bg\)/);
  });

  it("h0_l20_thin_glass_work_ink_and_link", () => {
    const shell = read("components/styles/components/shell.css");
    expect(shell).toContain(':root[data-glass-thin="true"] .mp-work-page {');
    const css = overlays();
    expect(css).toMatch(/:root\[data-glass-thin="true"\] \.mp-work-page \.mp-lib-meta-link\s*\{[^}]*color: var\(--color-ink-primary\)/);
    expect(css).toMatch(/:root\[data-glass-thin="true"\] \.mp-work-page \.mp-lib-meta-link\s*\{[^}]*text-decoration: underline/);
  });

  it("h0_l23_one_verb_per_dismiss_action", () => {
    expect(zhCN.clipboard.ignore).toBe("忽略");
    expect(zhCN.library.scrape.cancel).toBe("取消");
    expect(zhCN.library.scrape.discard).toBe("放弃");
    // LNK-3/H0 L23: the close button over the cover replaces 忽略 before the save;
    // 取消 stays while a save is running.
    const magnetDialog = read("features/clipboard/components/ClipboardMagnetDialog.tsx");
    expect(magnetDialog).not.toContain("labels.ignore");
    expect(magnetDialog).toContain("closeLabel={zhCN.common.close}");
    // LC-124 R4: ClipPopupView no longer has a waiting/saving phase or its cancel button.
    const popup = read("features/clipboard/components/ClipPopupView.tsx");
    expect(popup).not.toContain("labels.popupCancel");
    expect(popup).toContain("closeLabel={zhCN.common.close}");
    expect(popup).not.toMatch(/\{text\.discard\}|\{} 放弃/);
    const card = read("features/clipboard/components/ClipboardLinkCard.tsx");
    expect(card).toContain("IconButton");
    expect(card).toContain("zhCN.common.close");
  });

  it("h0_l16_drawer_has_close_and_scrim", () => {
    const panel = read("features/library/components/ScrapePanel.tsx");
    expect(panel).toContain("mp-scrape-scrim");
    expect(panel).toContain("label={text.close}");
    expect(panel).toContain('"--mp-scrape-top"');
  });
});
