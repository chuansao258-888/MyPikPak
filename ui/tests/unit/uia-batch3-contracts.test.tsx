import fs from "node:fs";
import path from "node:path";
import { describe, expect, it } from "vitest";
import {
  AA_TEXT_RATIO,
  DARK_TONE_INKS,
  DARK_TONE_PLATE,
  GLASS_ALPHA_BASE,
  GLASS_ALPHA_MAX,
  LIGHT_TONE_INKS,
  LIGHT_TONE_PLATE,
  WALL_SCRIM_ALPHA,
  WALL_TONE_ATTRIBUTE,
  applyWallTone,
  evaluateWallTone,
  readGlassAlpha,
  renderWallpaperRgb,
  resolveWallTone,
  sampleImageRgb,
} from "../../src/app/wallpaperTone";
import { transparencyToGlassAlphaScale } from "../../src/features/settings/state/helpers";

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

const SHELL_CSS = () => readSrc("components/styles/components/shell.css");
const SIDEBAR_CSS = () => readSrc("components/styles/components/sidebar.css");
const DETAILS_CSS = () => readSrc("components/styles/components/details-dialog.css");

function darkToneSidebarBlock(): string {
  const match = SIDEBAR_CSS().match(/:root\[data-wall-tone="dark"\][^{]*\.mp-sidebar\.mp-glass\s*\{([^}]*)\}/);
  expect(match, "dark-tone sidebar block not found").not.toBeNull();
  return match![1]!;
}

describe("UIA-R13 content column surface", () => {
  it("uia_r13_main_col_paints_the_content_surface_token", () => {
    const block = ruleBlock(SHELL_CSS(), ".mp-main-col");
    expect(block).toContain("background: var(--surface-content-bg);");
  });

  it("uia_r13_content_surface_keeps_its_0_64_floor", () => {
    expect(SHELL_CSS()).toContain(
      "--surface-content-bg: rgb(255 255 255 / max(0.64, min(0.98, calc(0.86 * var(--glass-alpha-scale)))));",
    );
  });
});

describe("UIA-R14 wallpaper-luminance-adaptive sidebar ink", () => {
  it("uia_r14_dark_wallpaper_resolves_to_the_dark_tone", () => {
    // Real dark wallpaper (mean sRGB ~ (12,14,18)) at transparency 100: glass alpha 0.42 * 0.35.
    const evaluation = evaluateWallTone({ wallpaperRgb: [12, 14, 18], glassAlpha: 0.147, glassThin: true });
    expect(evaluation.tone).toBe("dark");
    expect(evaluation.lightRatio).toBeLessThan(AA_TEXT_RATIO);
    expect(evaluation.darkRatio).toBeGreaterThanOrEqual(AA_TEXT_RATIO);
  });

  it("uia_r14_light_wallpaper_keeps_the_shipped_light_tone", () => {
    for (const glassAlpha of [0.147, 0.42, 0.672, 0.98]) {
      const evaluation = evaluateWallTone({ wallpaperRgb: [231, 236, 241], glassAlpha, glassThin: false });
      expect(evaluation.tone, `glassAlpha=${glassAlpha}`).toBe("light");
      expect(evaluation.lightRatio).toBeGreaterThanOrEqual(AA_TEXT_RATIO);
    }
  });

  it("uia_r14_unreadable_wallpaper_falls_back_to_the_light_tone", () => {
    // Not decoded yet, or a tainted canvas (the custom wallpaper protocol sends no CORS header).
    expect(sampleImageRgb(document.createElement("img"))).toBeNull();
    expect(resolveWallTone({ wallpaperRgb: [231, 236, 241], glassAlpha: 0.42, glassThin: false })).toBe("light");
  });

  it("uia_r14_brightness_and_image_opacity_are_part_of_the_rendered_wallpaper", () => {
    // 50% brightness on a mid grey, fully opaque image: the tone must see the darkened wall.
    expect(renderWallpaperRgb([120, 120, 120], 50, 1, [231, 236, 241])).toEqual([60, 60, 60]);
    // Hidden image (reduced transparency / high contrast): the solid wall shows instead.
    expect(renderWallpaperRgb([12, 14, 18], 100, 0, [231, 236, 241])).toEqual([231, 236, 241]);
  });

  it("uia_r14_apply_wall_tone_publishes_the_root_attribute", () => {
    const root = document.createElement("div");
    expect(root.getAttribute(WALL_TONE_ATTRIBUTE)).toBeNull();
    applyWallTone(root, "dark");
    expect(root.getAttribute(WALL_TONE_ATTRIBUTE)).toBe("dark");
    applyWallTone(root, "dark");
    expect(root.getAttribute(WALL_TONE_ATTRIBUTE)).toBe("dark");
    applyWallTone(root, "light");
    expect(root.getAttribute(WALL_TONE_ATTRIBUTE)).toBe("light");
  });

  it("uia_r14_preferences_hook_publishes_the_tone", () => {
    const source = readSrc("app/hooks/usePreferences.ts");
    expect(source).toContain('import { useWallpaperTone } from "./useWallpaperTone";');
    expect(source).toContain("useWallpaperTone({");
  });

  it("uia_r14_dark_tone_dims_the_glass_on_top_of_the_surface", () => {
    const block = darkToneSidebarBlock();
    expect(block).toContain("background-color: var(--surface-glass-bg);");
    expect(block).toContain(
      `background-image: linear-gradient(rgba(0, 0, 0, ${WALL_SCRIM_ALPHA}), rgba(0, 0, 0, ${WALL_SCRIM_ALPHA}));`,
    );
    // Longhands only: the shorthand would drop the scrim layer.
    expect(block).not.toMatch(/^\s*background:\s*var\(--surface-glass-bg\)/m);
  });

  it("uia_r14_dark_tone_flips_every_sidebar_ink_to_the_dark_set", () => {
    const block = darkToneSidebarBlock();
    expect(block).toContain("--color-ink-primary: #f4f6f9;");
    expect(block).toContain("--color-ink-secondary: #cfd6df;");
    expect(block).toContain("--color-ink-muted: #c3cbd6;");
    expect(block).toContain("--color-ink-subtle: #c3cbd6;");
    expect(block).toContain("--color-ink-location: #e2e7ee;");
    expect(block).toContain("--color-accent-text: #a9d6ff;");
    expect(block).toContain("--color-accent-link: #a9d6ff;");
    expect(block).toContain(`--color-accent-tint: rgba(255, 255, 255, ${DARK_TONE_PLATE.alpha});`);
  });

  it("uia_r14_brand_name_flips_under_the_dark_tone", () => {
    expect(SIDEBAR_CSS()).toMatch(
      /:root\[data-wall-tone="dark"\][^{]*\.mp-sidebar \.mp-brand-name\s*\{\s*color:\s*#ffffff;/,
    );
  });

  it("uia_r14_resolver_constants_match_the_css_they_predict", () => {
    expect(SHELL_CSS()).toContain("--color-ink-primary: #202124;");
    expect(readSrc("components/styles/tokens.css")).toContain("--color-ink-secondary: #405462;");
    expect(SHELL_CSS()).toContain("--color-accent-text: #004c9e;");
    expect(readSrc("components/styles/tokens.css")).toContain("--color-accent-tint: rgba(0, 122, 255, 0.12);");
    expect(LIGHT_TONE_INKS).toEqual({ primary: [0x20, 0x21, 0x24], secondary: [0x40, 0x54, 0x62], accent: [0x00, 0x4c, 0x9e] });
    expect(LIGHT_TONE_PLATE).toEqual({ rgb: [0, 122, 255], alpha: 0.12 });
    expect(DARK_TONE_INKS).toEqual({ primary: [0xf4, 0xf6, 0xf9], secondary: [0xcf, 0xd6, 0xdf], accent: [0xa9, 0xd6, 0xff] });
    expect(WALL_SCRIM_ALPHA).toBe(0.35);
    expect(SHELL_CSS()).toContain(
      `--glass-alpha: clamp(0, calc(${GLASS_ALPHA_BASE} * var(--glass-opacity-eff) * var(--glass-alpha-scale)), ${GLASS_ALPHA_MAX});`,
    );
  });

  it("uia_r14_light_tone_has_no_css_of_its_own", () => {
    expect(SIDEBAR_CSS()).not.toContain('data-wall-tone="light"');
  });

  it("uia_r14_dark_tone_never_wins_over_the_opaque_fallbacks", () => {
    const css = SIDEBAR_CSS();
    expect(css).toContain(
      "@media (prefers-reduced-transparency: no-preference) and (prefers-contrast: no-preference) and (forced-colors: none) {",
    );
    const darkRules = css.match(/:root\[data-wall-tone="dark"\][^{]*\{/g) ?? [];
    expect(darkRules.length).toBeGreaterThan(0);
    for (const selector of darkRules) {
      expect(selector).toContain(':not([data-reduced-transparency="true"]):not([data-high-contrast="true"])');
    }
  });
});

describe("UIA-R14 transparency slider stays monotonic", () => {
  it("uia_r14_glass_alpha_scale_never_rises_with_transparency", () => {
    let previous = Number.POSITIVE_INFINITY;
    for (let transparency = 0; transparency <= 100; transparency += 1) {
      const scale = transparencyToGlassAlphaScale(transparency);
      expect(scale, `transparency=${transparency}`).toBeLessThanOrEqual(previous);
      previous = scale;
    }
    expect(transparencyToGlassAlphaScale(50)).toBe(1);
    expect(transparencyToGlassAlphaScale(100)).toBe(0.35);
  });

  it("uia_r14_glass_alpha_never_rises_from_transparency_50_to_100", () => {
    const root = document.createElement("div");
    let previous = Number.POSITIVE_INFINITY;
    for (let transparency = 50; transparency <= 100; transparency += 1) {
      root.style.setProperty("--glass-alpha-scale", String(transparencyToGlassAlphaScale(transparency)));
      const alpha = readGlassAlpha(root);
      expect(alpha, `transparency=${transparency}`).toBeLessThanOrEqual(previous);
      previous = alpha;
    }
    expect(previous).toBeCloseTo(0.42 * 0.35, 5);
  });

  it("uia_r14_glass_alpha_lower_clamp_is_still_zero", () => {
    expect(SHELL_CSS()).toContain(
      "--glass-alpha: clamp(0, calc(0.42 * var(--glass-opacity-eff) * var(--glass-alpha-scale)), 0.98);",
    );
  });

  it("uia_r14_dark_tone_block_does_not_touch_the_glass_alpha_tokens", () => {
    const block = darkToneSidebarBlock();
    expect(block).not.toContain("--glass-alpha");
    expect(block).not.toContain("--glass-alpha-scale");
    expect(SIDEBAR_CSS()).not.toContain("--surface-content-bg");
  });
});

describe("UIA-R15 details dialog text-heavy panel", () => {
  it("uia_r15_details_dialog_uses_the_elevated_glass_variant", () => {
    const block = ruleBlock(DETAILS_CSS(), ".mp-dialog.mp-dialog--details");
    expect(block).toContain("background: var(--surface-elevated-bg);");
    expect(block).toContain("backdrop-filter: var(--surface-elevated-filter);");
  });

  it("uia_r15_details_dialog_scopes_a_darker_link_ink_outside_forced_colors", () => {
    expect(DETAILS_CSS()).toMatch(
      /@media \(forced-colors: none\)\s*\{\s*\.mp-dialog\.mp-dialog--details\s*\{\s*--color-accent-link: var\(--color-accent-text\);/,
    );
  });

  it("uia_r15_detail_links_still_consume_the_accent_link_token", () => {
    const css = DETAILS_CSS();
    for (const selector of [".mp-detail-link", ".mp-detail-source-link"]) {
      expect(ruleBlock(css, selector), selector).toContain("color: var(--color-accent-link)");
    }
  });
});
