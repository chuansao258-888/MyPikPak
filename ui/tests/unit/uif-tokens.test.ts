import fs from "node:fs";
import path from "node:path";
import postcss, { type AtRule } from "postcss";
import { renderHook } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { DURATION, EASE, animate, resolveDuration } from "../../src/components/motion";
import {
  SHORTCUT_SCOPES,
  createShortcutRegistry,
  useShortcut,
  type ShortcutRegistry,
} from "../../src/components/shortcuts";

const UI_ROOT = path.resolve(import.meta.dirname, "../..");
const SRC_ROOT = path.join(UI_ROOT, "src");
const TOKENS_FILE = path.join(SRC_ROOT, "components/styles/tokens.css");
const MOTION_REDUCED_FILE = path.join(SRC_ROOT, "components/styles/motion-reduced.css");

const SPACING_PROP =
  /^(?:padding|margin)(?:-(?:top|right|bottom|left|inline|block|inline-start|inline-end|block-start|block-end))?$|^(?:row-|column-)?gap$/i;
const RADIUS_PROP =
  /^(?:border-radius|border-(?:top|bottom)-(?:left|right)-radius|border-(?:start|end)-(?:start|end)-radius)$/i;
const PX_LITERAL = /(?:^|[^\w.-])(-?(?:\d+\.?\d*|\.\d+))px\b/gi;

function normalizeValue(value: string): string {
  return value.trim().replace(/\s+/g, " ").toLowerCase();
}

function parseTokens(css: string): Map<string, string> {
  const tokens = new Map<string, string>();
  postcss.parse(css).walkDecls((decl) => {
    if (!decl.prop.startsWith("--")) return;
    tokens.set(decl.prop, normalizeValue(decl.value));
  });
  return tokens;
}

function collectCssFiles(dir: string): string[] {
  const results: string[] = [];
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) results.push(...collectCssFiles(full));
    else if (entry.name.endsWith(".css")) results.push(full);
  }
  return results;
}

function valuesForPrefix(tokens: Map<string, string>, prefix: string): Set<string> {
  return new Set(
    [...tokens.entries()].filter(([name]) => name.startsWith(prefix)).map(([, value]) => value),
  );
}

function pxValues(value: string): string[] {
  return [...value.matchAll(PX_LITERAL)].flatMap((match) => (match[1] ? [`${match[1]}px`] : []));
}

function selectorSpecificity(selector: string): [number, number, number] {
  let rest = selector.trim();
  let ids = 0;
  let classes = 0;
  let types = 0;
  rest = rest.replace(/\[[^\]]*\]/g, () => {
    classes += 1;
    return " ";
  });
  rest = rest.replace(/::[\w-]+(?:\([^)]*\))?/g, () => {
    types += 1;
    return " ";
  });
  rest = rest.replace(/:[\w-]+(?:\([^)]*\))?/g, () => {
    classes += 1;
    return " ";
  });
  rest = rest.replace(/#[\w-]+/g, () => {
    ids += 1;
    return " ";
  });
  rest = rest.replace(/\.[\w-]+/g, () => {
    classes += 1;
    return " ";
  });
  for (const _token of rest.match(/[a-zA-Z][\w-]*/g) ?? []) types += 1;
  return [ids, classes, types];
}

function specificityOutranks(a: readonly [number, number, number], b: readonly [number, number, number]): boolean {
  for (let i = 0; i < 3; i += 1) {
    if (a[i] !== b[i]) return (a[i] as number) > (b[i] as number);
  }
  return false;
}

function classTokens(selector: string): string[] {
  return [...selector.matchAll(/\.[\w-]+/g)].map((match) => match[0]);
}

function motionFamily(prop: string): string | null {
  if (prop === "animation" || prop.startsWith("animation-")) return "animation";
  if (prop === "transition" || prop.startsWith("transition-")) return "transition";
  return null;
}

function zTokenValues(css: string): Map<string, string> {
  const raw = new Map<string, string>();
  postcss.parse(css).walkDecls((decl) => {
    if (decl.prop.startsWith("--z-")) raw.set(decl.prop, normalizeValue(decl.value));
  });
  return raw;
}

function resolveZToken(raw: ReadonlyMap<string, string>, name: string, seen = new Set<string>()): number {
  const value = raw.get(name);
  if (value === undefined) throw new Error(`missing ${name}`);
  if (/^-?\d+$/.test(value)) return Number(value);
  const alias = /^var\((--z-[a-z0-9-]+)\)$/i.exec(value);
  if (alias?.[1] && !seen.has(alias[1])) {
    seen.add(name);
    return resolveZToken(raw, alias[1], seen);
  }
  throw new Error(`cannot resolve ${name}: ${value}`);
}

const registries: ShortcutRegistry[] = [];

afterEach(() => {
  for (const registry of registries.splice(0)) registry.dispose();
  delete document.documentElement.dataset.reducedMotion;
});

function press(key: string, init: KeyboardEventInit = {}): KeyboardEvent {
  const event = new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true, ...init });
  window.dispatchEvent(event);
  return event;
}

function release(key: string, init: KeyboardEventInit = {}): KeyboardEvent {
  const event = new KeyboardEvent("keyup", { key, bubbles: true, cancelable: true, ...init });
  window.dispatchEvent(event);
  return event;
}

describe("uif_tokens", () => {
  it("tokens_cover_audit_literals", () => {
    const tokens = parseTokens(fs.readFileSync(TOKENS_FILE, "utf8"));
    const fontValues = valuesForPrefix(tokens, "--font-size-");
    const spaceValues = valuesForPrefix(tokens, "--space-");
    const radiusValues = valuesForPrefix(tokens, "--radius-");
    const shadowValues = valuesForPrefix(tokens, "--shadow-");

    for (const step of [10, 11, 12, 13, 14, 15, 16, 17, 18, 20, 24, 28, 32, 40]) {
      expect(tokens.get(`--font-size-${step}`), `--font-size-${step}`).toBe(`${step}px`);
    }

    const fontLiterals = new Set<string>();
    const spaceLiterals = new Set<string>();
    const radiusLiterals = new Set<string>();
    const shadowLiterals = new Set<string>();

    // Non-vacuity (UIF Phase 2, ruling R2): literal counts shrink to ~0 as
    // features migrate to tokens, so the scan itself must prove it ran.
    const cssFiles = collectCssFiles(SRC_ROOT).filter((file) => file !== TOKENS_FILE);
    let scannedDecls = 0;
    for (const file of cssFiles) {
      const root = postcss.parse(fs.readFileSync(file, "utf8"));
      root.walkDecls((decl) => {
        scannedDecls += 1;
        const prop = decl.prop.toLowerCase();
        if (prop === "font-size") {
          for (const value of pxValues(decl.value)) fontLiterals.add(value);
        } else if (SPACING_PROP.test(prop)) {
          for (const value of pxValues(decl.value)) {
            if (Number.parseFloat(value) !== 0) spaceLiterals.add(value);
          }
        } else if (RADIUS_PROP.test(prop)) {
          for (const value of pxValues(decl.value)) radiusLiterals.add(value);
        } else if (prop === "box-shadow") {
          const value = decl.value.trim();
          if (value.toLowerCase() !== "none" && !/var\(/i.test(value)) {
            shadowLiterals.add(normalizeValue(value));
          }
        }
      });
    }

    expect(cssFiles.length).toBeGreaterThan(20);
    expect(scannedDecls).toBeGreaterThan(1000);

    const missingFonts = [...fontLiterals].filter((value) => !fontValues.has(value));
    const missingSpaces = [...spaceLiterals].filter((value) => !spaceValues.has(value));
    const missingRadii = [...radiusLiterals].filter((value) => !radiusValues.has(value));
    const missingShadows = [...shadowLiterals].filter((value) => !shadowValues.has(value));
    expect(missingFonts).toEqual([]);
    expect(missingSpaces).toEqual([]);
    expect(missingRadii).toEqual([]);
    expect(missingShadows).toEqual([]);

    expect(tokens.get("--focus-ring")).toMatch(/^2px solid var\(--color-accent-ring\)$/);
  });

  it("z_layers_ordered_and_menu_alias", () => {
    const raw = zTokenValues(fs.readFileSync(TOKENS_FILE, "utf8"));
    const ordered = [
      "--z-base",
      "--z-sticky",
      "--z-raised",
      "--z-selection-bar",
      "--z-popover",
      "--z-dialog",
      "--z-toast",
      "--z-dialog-popover",
      "--z-critical",
    ];
    const values = ordered.map((name) => resolveZToken(raw, name));
    for (let i = 1; i < values.length; i += 1) {
      expect(values[i], `${ordered[i]} must stay above ${ordered[i - 1]}`).toBeGreaterThan(values[i - 1] as number);
    }

    expect(resolveZToken(raw, "--z-selection-bar")).toBe(20);
    expect(resolveZToken(raw, "--z-popover")).toBe(30);
    expect(resolveZToken(raw, "--z-dialog")).toBe(40);
    expect(resolveZToken(raw, "--z-toast")).toBe(50);
    expect(resolveZToken(raw, "--z-dialog-popover")).toBe(60);
    expect(resolveZToken(raw, "--z-dialog-popover")).toBeGreaterThan(resolveZToken(raw, "--z-dialog"));

    const menuRaw = raw.get("--z-menu");
    expect(menuRaw).toBeUndefined();
    expect(raw.has("--z-menu")).toBe(false);
    expect(raw.has("--z-popover")).toBe(true);
  });

  it("motion_reduced_exceptions_present", () => {
    const css = fs.readFileSync(MOTION_REDUCED_FILE, "utf8");
    const root = postcss.parse(css);
    const mediaDecls: { selector: string; prop: string; value: string }[] = [];
    root.walkAtRules("media", (atRule) => {
      if (!/prefers-reduced-motion:\s*reduce/i.test(atRule.params)) return;
      atRule.walkRules((rule) => {
        rule.walkDecls((decl) => {
          mediaDecls.push({
            selector: rule.selector,
            prop: decl.prop.toLowerCase(),
            value: normalizeValue(decl.value),
          });
        });
      });
    });
    const hasMedia = (selector: string, prop: string, valuePart: string) =>
      mediaDecls.some(
        (decl) =>
          decl.selector.includes(selector) &&
          decl.prop === prop &&
          decl.value.includes(valuePart.toLowerCase()),
      );

    expect(hasMedia(".mp-player-loading-ring", "animation", "mp-player-loading-pulse")).toBe(true);
    expect(hasMedia(".mp-login-qr-svg", "animation", "login-qr-fade")).toBe(true);
    expect(hasMedia(".mp-login-qr-expired", "animation", "login-fade-in")).toBe(true);
    expect(hasMedia(".mp-spinner", "animation", "none")).toBe(true);
    expect(hasMedia(".mp-progress-fill", "animation", "none")).toBe(true);

    const attrDecls: { selector: string; prop: string; value: string }[] = [];
    root.walkRules((rule) => {
      if (!rule.selector.includes('data-reduced-motion="true"')) return;
      rule.walkDecls((decl) => {
        attrDecls.push({
          selector: rule.selector,
          prop: decl.prop.toLowerCase(),
          value: normalizeValue(decl.value),
        });
      });
    });
    expect(
      attrDecls.some(
        (decl) =>
          decl.selector.includes(".mp-player-loading-ring") &&
          decl.value.includes("mp-player-loading-pulse"),
      ),
    ).toBe(true);
    expect(
      attrDecls.some(
        (decl) => decl.selector.includes(".mp-login-qr-svg") && decl.value.includes("login-qr-fade"),
      ),
    ).toBe(true);
    expect(
      attrDecls.some(
        (decl) => decl.selector.includes(".mp-spinner") && decl.prop === "animation" && decl.value === "none",
      ),
    ).toBe(true);

    for (const relativeFile of ["src/main.tsx", "src/viewerMain.tsx", "preview/main.tsx", "preview/viewerMain.tsx"]) {
      const source = fs.readFileSync(path.join(UI_ROOT, relativeFile), "utf8");
      expect(source, relativeFile).toContain("tokens.css");
      expect(source, relativeFile).toContain("motion-reduced.css");
    }
  });

  it("motion_reduced_is_the_only_home", () => {
    const playerOrLogin = /\.mp-(?:player|login)-/;
    const offenders = new Set<string>();

    for (const file of collectCssFiles(SRC_ROOT)) {
      if (file === MOTION_REDUCED_FILE) continue;
      const relative = path.relative(SRC_ROOT, file).replace(/\\/g, "/");
      const root = postcss.parse(fs.readFileSync(file, "utf8"));
      root.walkAtRules("media", (atRule) => {
        if (!/prefers-reduced-motion:\s*reduce/i.test(atRule.params)) return;
        atRule.walkRules((rule) => {
          if (playerOrLogin.test(rule.selector)) {
            offenders.add(`${relative}: @media (prefers-reduced-motion: reduce) { ${rule.selector} }`);
          }
        });
      });
      root.walkRules((rule) => {
        if (!rule.selector.includes('data-reduced-motion="true"')) return;
        if (playerOrLogin.test(rule.selector)) {
          offenders.add(`${relative}: ${rule.selector}`);
        }
      });
    }
    expect(offenders.size).toBe(0);

    const home = postcss.parse(fs.readFileSync(MOTION_REDUCED_FILE, "utf8"));
    const homeSelectors: string[] = [];
    home.walkRules((rule) => {
      homeSelectors.push(rule.selector);
    });
    for (const className of [
      ".mp-player-loading-cover",
      ".mp-player-loading-ring",
      ".mp-player-chrome",
      ".mp-player-bottom-bar",
      ".mp-player-volume-slider-wrap",
      ".mp-login-qr-expired",
      ".mp-login-notice",
      ".mp-login-status-box",
      ".mp-login-qr-svg",
    ]) {
      expect(homeSelectors.some((selector) => selector.includes(className)), className).toBe(true);
    }
  });

  it("motion_reduced_rules_outrank_base_rules", () => {
    type BaseRule = { file: string; selector: string; families: Set<string> };
    const baseRules: BaseRule[] = [];

    for (const file of collectCssFiles(SRC_ROOT)) {
      if (file === MOTION_REDUCED_FILE || file === TOKENS_FILE) continue;
      const relative = path.relative(SRC_ROOT, file).replace(/\\/g, "/");
      const root = postcss.parse(fs.readFileSync(file, "utf8"));
      root.walkRules((rule) => {
        const parent = rule.parent;
        if (parent?.type === "atrule" && /prefers-reduced-motion/i.test((parent as AtRule).params)) return;
        if (rule.selector.includes("data-reduced-motion")) return;
        const families = new Set<string>();
        rule.walkDecls((decl) => {
          const family = motionFamily(decl.prop.toLowerCase());
          if (family) families.add(family);
        });
        for (const selector of rule.selectors) {
          if (!/\.mp-/.test(selector)) continue;
          baseRules.push({ file: relative, selector, families });
        }
      });
    }

    const motionRoot = postcss.parse(fs.readFileSync(MOTION_REDUCED_FILE, "utf8"));
    const failures: string[] = [];
    let movedSelectors = 0;
    let comparedPairs = 0;

    motionRoot.walkRules((rule) => {
      const movedFamilies = new Set<string>();
      rule.walkDecls((decl) => {
        const family = motionFamily(decl.prop.toLowerCase());
        if (family) movedFamilies.add(family);
      });
      for (const movedSelector of rule.selectors) {
        movedSelectors += 1;
        const targetClasses = classTokens(movedSelector).join(" ");
        expect(targetClasses, movedSelector).not.toBe("");
        const matching = baseRules.filter(
          (base) =>
            classTokens(base.selector).join(" ") === targetClasses &&
            [...base.families].some((family) => movedFamilies.has(family)),
        );
        const movedSpec = selectorSpecificity(movedSelector);
        for (const base of matching) {
          comparedPairs += 1;
          const baseSpec = selectorSpecificity(base.selector);
          if (!specificityOutranks(movedSpec, baseSpec)) {
            failures.push(
              `${movedSelector} (${movedSpec.join(",")}) must outrank ${base.file}: ${base.selector} (${baseSpec.join(",")})`,
            );
          }
        }
      }
    });

    expect(movedSelectors).toBeGreaterThan(0);
    expect(comparedPairs).toBeGreaterThan(0);
    expect(failures).toEqual([]);
  });

  it("motion_duration_ease_and_animate_use_tokens", () => {
    expect(DURATION).toMatchObject({
      fast: 140,
      normal: 220,
      slow: 300,
      exit: 154,
      coverCrossfade: 160,
      reduced: 120,
    });
    expect(EASE.standard).toBe("cubic-bezier(0.2, 0, 0, 1)");
    expect(EASE.exit).toBe("cubic-bezier(0.3, 0, 1, 1)");
    expect(resolveDuration("fast")).toBe(140);
    expect(resolveDuration("slow", true)).toBe(DURATION.reduced);

    const element = document.createElement("div");
    const animateMock = vi.fn(() => ({} as Animation));
    Object.defineProperty(element, "animate", { value: animateMock, configurable: true });
    animate(element, [{ opacity: 0 }, { opacity: 1 }], { duration: "fast" });
    expect(animateMock).toHaveBeenCalledWith(
      [{ opacity: 0 }, { opacity: 1 }],
      expect.objectContaining({ duration: 140, easing: EASE.standard, fill: "both" }),
    );

    document.documentElement.dataset.reducedMotion = "true";
    animate(element, [{ opacity: 0 }, { opacity: 1 }], { duration: "slow" });
    expect(animateMock).toHaveBeenLastCalledWith(
      expect.anything(),
      expect.objectContaining({ duration: DURATION.reduced, easing: EASE.reduced }),
    );

    expect(animate(null, [{ opacity: 0 }], { duration: "fast" })).toBeNull();
  });

  it("shortcut_registry_scopes_and_conflicts", () => {
    const registry = createShortcutRegistry();
    registries.push(registry);
    expect([...SHORTCUT_SCOPES]).toEqual(["window", "overlay", "player", "fallback"]);

    const windowHandler = vi.fn();
    const overlayHandler = vi.fn();
    const base = registry.register({ id: "dismiss", keys: "Escape", scope: "window", handler: windowHandler });
    const overlay = registry.register({ id: "dismiss", keys: "Escape", scope: "overlay", handler: overlayHandler });
    expect(base.conflicts).toEqual([]);
    expect(overlay.conflicts).toEqual([]);

    press("Escape");
    expect(overlayHandler).toHaveBeenCalledTimes(1);
    expect(windowHandler).not.toHaveBeenCalled();
    // KBD-4: `fallback` runs only when no other scope took the key (the reload guard).
    const fallbackHandler = vi.fn();
    const fallback = registry.register({ id: "guard", keys: "Escape", scope: "fallback", handler: fallbackHandler });
    expect(fallback.conflicts).toEqual([]);
    overlay.unregister();
    press("Escape");
    expect(windowHandler).toHaveBeenCalledTimes(1);
    expect(fallbackHandler).not.toHaveBeenCalled();
    base.unregister();
    press("Escape");
    expect(fallbackHandler).toHaveBeenCalledTimes(1);
    expect(windowHandler).toHaveBeenCalledTimes(1);
    fallback.unregister();

    const search = vi.fn();
    const searchReg = registry.register({
      id: "search.open",
      keys: "Ctrl+Shift+K",
      scope: "window",
      handler: search,
    });
    expect(searchReg.conflicts).toEqual([]);

    const conflict = registry.register({
      id: "search.other",
      keys: "shift+ctrl+k",
      scope: "window",
      handler: vi.fn(),
    });
    expect(conflict.conflicts).toEqual([
      { scope: "window", chord: "ctrl+shift+k", existingId: "search.open", incomingId: "search.other" },
    ]);
    expect(registry.getConflicts()).toEqual(conflict.conflicts);
    press("k", { ctrlKey: true, shiftKey: true });
    expect(search).toHaveBeenCalledTimes(1);

    const playerReg = registry.register({
      id: "player.open",
      keys: "ctrl+shift+k",
      scope: "player",
      handler: vi.fn(),
    });
    expect(playerReg.conflicts).toEqual([]);
    const altReg = registry.register({
      id: "search.alt",
      keys: "ctrl+alt+k",
      scope: "window",
      handler: vi.fn(),
    });
    expect(altReg.conflicts).toEqual([]);
  });

  it("shortcut_repeat_held_keys", () => {
    const registry = createShortcutRegistry();
    registries.push(registry);

    const once = vi.fn();
    const repeated = vi.fn();
    const held = vi.fn();
    registry.register({ id: "delete", keys: "Delete", handler: once });
    registry.register({ id: "next", keys: "ArrowDown", repeat: true, handler: repeated });
    const holdReg = registry.register({ id: "seek", keys: "Space", hold: true, handler: held });

    expect(press("Delete").defaultPrevented).toBe(true);
    expect(press("Delete", { repeat: true }).defaultPrevented).toBe(false);
    expect(once).toHaveBeenCalledTimes(1);
    expect(once.mock.calls[0]?.[0]).toMatchObject({ id: "delete", phase: "down", repeat: false, held: true });

    press("ArrowDown");
    press("ArrowDown", { repeat: true });
    expect(repeated).toHaveBeenCalledTimes(2);
    expect(repeated.mock.calls[0]?.[0]).toMatchObject({ repeat: false, phase: "down" });
    expect(repeated.mock.calls[1]?.[0]).toMatchObject({ repeat: true, phase: "down", held: true });

    press(" ");
    expect(held).toHaveBeenCalledTimes(1);
    expect(held.mock.calls[0]?.[0]).toMatchObject({ id: "seek", phase: "down", repeat: false, held: true });
    expect(registry.isHeld("seek")).toBe(true);
    press(" ", { repeat: true });
    expect(held).toHaveBeenCalledTimes(1);
    expect(registry.isHeld("seek")).toBe(true);

    release(" ");
    expect(held).toHaveBeenCalledTimes(2);
    expect(held.mock.calls[1]?.[0]).toMatchObject({ id: "seek", phase: "up", repeat: false, held: false });
    expect(registry.isHeld("seek")).toBe(false);
    expect(registry.isHeld("seek", "overlay")).toBe(false);

    holdReg.unregister();
  });

  it("use_shortcut_registers_and_unregisters_through_shared_registry", () => {
    const handler = vi.fn();
    const { unmount } = renderHook(() => useShortcut("test.hook", "ctrl+m", handler, { scope: "window" }));
    press("m", { ctrlKey: true });
    expect(handler).toHaveBeenCalledTimes(1);
    expect(handler.mock.calls[0]?.[0]).toMatchObject({ id: "test.hook", scope: "window", phase: "down" });
    unmount();
    press("m", { ctrlKey: true });
    expect(handler).toHaveBeenCalledTimes(1);
  });

  it("shortcut_literal_plus_chord_parses_and_matches_shifted_or_numpad_plus", () => {
    const registry = createShortcutRegistry();
    registries.push(registry);
    const zoom = vi.fn();
    const reg = registry.register({ id: "viewer.zoom-in", keys: ["=", "+"], handler: zoom });
    expect(reg.conflicts).toEqual([]);
    press("+", { shiftKey: true });
    press("+");
    press("=");
    expect(zoom).toHaveBeenCalledTimes(3);
    expect(zoom.mock.calls[0]?.[0]).toMatchObject({ id: "viewer.zoom-in", phase: "down" });
  });
});
