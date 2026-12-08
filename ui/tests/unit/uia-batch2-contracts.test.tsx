import fs from "node:fs";
import path from "node:path";
import { describe, expect, it } from "vitest";
import * as motion from "../../src/components/motion";

const UI_ROOT = path.resolve(import.meta.dirname, "../..");
const SRC_ROOT = path.join(UI_ROOT, "src");

function readSrc(relativePath: string): string {
  return fs.readFileSync(path.join(SRC_ROOT, relativePath), "utf8");
}

function ruleBlock(css: string, selector: string): string {
  const escaped = selector.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  const match = css.match(new RegExp(`${escaped}\\s*\\{([^}]*)\\}`));
  expect(match, `rule ${selector} not found`).not.toBeNull();
  return match![1]!;
}

function collectCssFiles(dir: string): string[] {
  const found: string[] = [];
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) found.push(...collectCssFiles(full));
    else if (entry.name.endsWith(".css")) found.push(full);
  }
  return found;
}

describe("UIA-R8 high contrast hides the wallpaper", () => {
  it("uia_r8_both_high_contrast_blocks_zero_wall_image_opacity", () => {
    const tokens = readSrc("components/styles/tokens.css");
    const mediaBlock = tokens.match(/@media \(prefers-contrast: more\)\s*\{\s*:root\s*\{([^}]*)\}/);
    expect(mediaBlock, "prefers-contrast media block not found").not.toBeNull();
    expect(mediaBlock![1]).toContain("--surface-wall-image-opacity: 0;");
    const attributeBlock = tokens.match(/:root\[data-high-contrast="true"\]\s*\{([^}]*)\}/);
    expect(attributeBlock, "data-high-contrast block not found").not.toBeNull();
    expect(attributeBlock![1]).toContain("--surface-wall-image-opacity: 0;");
  });
});

describe("UIA-R9 no half-step font sizes", () => {
  it("uia_r9_no_12_5px_or_13_5px_in_any_src_css", () => {
    const offenders = collectCssFiles(SRC_ROOT)
      .filter(file => /12\.5px|13\.5px/.test(fs.readFileSync(file, "utf8")))
      .map(file => path.relative(SRC_ROOT, file));
    expect(offenders).toEqual([]);
  });

  it("uia_r9_half_steps_normalized_down_without_touching_14px", () => {
    expect(readSrc("components/styles/features/trash.css")).toContain("font-size: 12px;");
    expect(readSrc("components/styles/components/menu.css")).toContain("font-size: 13px;");
    expect(readSrc("components/styles/components/dialog.css")).toContain("font-size: 14px;");
  });
});

describe("UIA-R10 view toggle hit target", () => {
  it("uia_r10_view_toggle_btn_height_is_28px", () => {
    const block = ruleBlock(readSrc("components/styles/components/content.css"), ".mp-view-toggle-btn");
    expect(block).toContain("height: 28px;");
    expect(block).not.toContain("height: 26px;");
  });
});

describe("UIA-R11 motion consistency", () => {
  it("uia_r11_selection_bar_has_no_clip_path", () => {
    const css = readSrc("components/styles/components/selection-bar.css");
    expect(css).not.toContain("clip-path");
    expect(css).toContain("translate var(--motion-duration-exit) var(--motion-ease-standard)");
    expect(css).toContain("translate var(--motion-duration-normal) var(--motion-ease-standard)");
    expect(css).toContain("opacity var(--motion-duration-exit) var(--motion-ease-standard)");
    expect(css).toContain("visibility var(--motion-duration-exit) var(--motion-ease-standard)");
  });

  it("uia_r11_login_error_shake_is_three_damped_reversals", () => {
    const source = readSrc("features/login/motion/useLoginMotion.ts");
    expect(source).toContain("[0, -6, 6, -4, 4, 0]");
    expect(source).not.toContain("[0, -6, 6, -6, 6, -6, 6, 0]");
    expect(source).toMatch(/\{ duration: 300, easing: "cubic-bezier\(0\.2, 0, 0, 1\)" \}/);
  });

  it("uia_r11_dialog_exit_duration_matches_exit_token_154ms", () => {
    const source = readSrc("components/Dialog.tsx");
    expect(source).toContain("const duration = reduced ? 120 : 154;");
    expect(source).not.toContain("reduced ? 120 : 160");
    expect(readSrc("components/styles/tokens.css")).toContain("--motion-duration-exit: 154ms");
  });
});

describe("UIA-R12 dead spring exports removed", () => {
  it("uia_r12_motion_module_no_longer_exports_bouncy_or_snappy", () => {
    const source = readSrc("components/motion.ts");
    expect(source).not.toContain("SPRING_BOUNCY_EASING");
    expect(source).not.toContain("SPRING_SNAPPY_EASING");
    expect("SPRING_BOUNCY_EASING" in motion).toBe(false);
    expect("SPRING_SNAPPY_EASING" in motion).toBe(false);
  });
});