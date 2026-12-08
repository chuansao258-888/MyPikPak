import fs from "node:fs";
import path from "node:path";
import { describe, expect, it } from "vitest";

const UI_ROOT = path.resolve(import.meta.dirname, "../..");

function readCss(relativePath: string): string {
  return fs.readFileSync(path.join(UI_ROOT, "src/components/styles", relativePath), "utf8");
}

function ruleBlock(css: string, selector: string): string {
  const escaped = selector.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  const match = css.match(new RegExp(`${escaped}\\s*\\{([^}]*)\\}`));
  expect(match, `rule ${selector} not found`).not.toBeNull();
  return match![1]!;
}

describe("UIA-R1 glass panel link & badge contrast", () => {
  it("uia_r1_detail_links_use_accent_link_and_underline", () => {
    const css = readCss("components/details-dialog.css");
    for (const selector of [".mp-detail-link", ".mp-detail-source-link"]) {
      const block = ruleBlock(css, selector);
      expect(block, selector).toContain("color: var(--color-accent-link)");
      expect(block, selector).toContain("text-decoration: underline");
      expect(block, selector).toContain("text-underline-offset: 2px");
      expect(block, selector).not.toContain("color: var(--color-accent);");
    }
  });

  it("uia_r1_clipboard_badge_uses_accent_link", () => {
    const block = ruleBlock(readCss("features/clipboard.css"), ".mp-clipboard-dialog-badge");
    expect(block).toContain("color: var(--color-accent-link)");
  });
});

describe("UIA-R2 readability floor for content, card and elevated glass", () => {
  it("uia_r2_surface_content_bg_floor_is_0_64", () => {
    const css = readCss("components/shell.css");
    expect(css).toContain(
      "--surface-content-bg: rgb(255 255 255 / max(0.64, min(0.98, calc(0.86 * var(--glass-alpha-scale)))));",
    );
    expect(css).not.toMatch(/--surface-content-bg:[^;]*max\(0\.30/);
  });

  it("uia_r2_glass_el_alpha_floor_is_0_64", () => {
    const css = readCss("components/shell.css");
    expect(css).toContain(
      "--glass-el-alpha: max(0.64, min(0.98, calc(0.8 * (0.5 + 0.5 * var(--glass-opacity-eff)) * var(--glass-alpha-scale))));",
    );
    expect(css).not.toMatch(/--glass-el-alpha:[^;]*max\(0\.30/);
  });

  it("uia_r2_surface_card_bg_floor_is_0_64", () => {
    const css = readCss("tokens.css");
    expect(css).toContain(
      "--surface-card-bg: rgb(255 255 255 / max(0.64, min(0.98, calc(0.86 * var(--glass-alpha-scale)))));",
    );
    expect(css).not.toMatch(/--surface-card-bg:[^;]*max\(0\.30/);
  });
});

describe("UIA-R5 darkened modal backdrop", () => {
  const css = () => readCss("components/dialog.css");

  it("uia_r5_dialog_mask_default_is_dark_veil_with_blur", () => {
    const blocks = css().match(/\.mp-dialog-mask\s*\{[^}]*\}/g) ?? [];
    const withBackground = blocks.filter((block) => block.includes("background:"));
    expect(withBackground.length).toBeGreaterThan(0);
    for (const block of withBackground) {
      expect(block).toContain("background: rgba(15, 23, 42, 0.22)");
      expect(block).not.toContain("rgba(255, 255, 255, 0.03)");
      expect(block).not.toContain("rgb(25 42 65 / 18%)");
    }
    expect(css()).toContain("-webkit-backdrop-filter: blur(18px)");
    expect(css()).toContain("backdrop-filter: blur(18px)");
  });

  it("uia_r5_dead_mask_rules_removed_but_reduced_transparency_overrides_kept", () => {
    const source = css();
    expect(source).not.toContain("rgb(25 42 65 / 18%)");
    expect(source).not.toContain("rgb(25 42 65 / 32%)");
    expect(source).toMatch(
      /@media \(prefers-reduced-transparency: reduce\)\s*\{\s*\.mp-dialog-mask,\s*\.mp-dialog::backdrop\s*\{[^}]*background:\s*rgba\(15, 23, 42, 0\.24\);[^}]*backdrop-filter:\s*none;/,
    );
    expect(source).toMatch(
      /:root\[data-reduced-transparency="true"\] \.mp-dialog-mask,\s*:root\[data-reduced-transparency="true"\] \.mp-dialog::backdrop\s*\{[^}]*background:\s*rgba\(15, 23, 42, 0\.24\);[^}]*backdrop-filter:\s*none;/,
    );
  });
});

describe("UIA-R6 tokens replace hardcoded surfaces", () => {
  it("uia_r6_drive_menu_uses_surface_menu_bg_token", () => {
    const block = ruleBlock(readCss("components/menu.css"), ".mp-drive-menu");
    expect(block).toContain("background: var(--surface-menu-bg)");
    expect(block).not.toContain("rgb(248 249 252 / 96%)");
    // The token must exist with a real alpha (shell.css glass-el tier).
    expect(readCss("components/shell.css")).toContain(
      "--surface-menu-bg: rgb(246 248 251 / var(--glass-el-alpha));",
    );
  });

  it("uia_r6_work_frame_label_scrim_meets_contrast_floor", () => {
    const block = ruleBlock(readCss("features/collections-works.css"), ".mp-work-frame-label");
    expect(block).toContain("background: rgba(15, 23, 42, 0.62)");
    expect(block).toContain("color: #ffffff");
    expect(block).not.toContain("rgba(0, 0, 0, .35)");
  });

  it("uia_r6_clipboard_badge_uses_accent_tint_token", () => {
    const css = readCss("features/clipboard.css");
    const block = ruleBlock(css, ".mp-clipboard-dialog-badge");
    expect(block).toContain("background: var(--color-accent-tint)");
    expect(css).not.toContain("rgba(0, 113, 227, 0.12)");
  });
});