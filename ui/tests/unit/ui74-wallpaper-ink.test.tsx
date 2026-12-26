// @vitest-environment jsdom
import fs from "node:fs";
import path from "node:path";
import { act, cleanup, render, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { cardWhite, contentPanelWhite, meanLuminance, setInkAttributes, thinGlassWhite, wallInks } from "../../src/app/appearance/wallpaperInk";
import { usePreferences } from "../../src/app/hooks/usePreferences";
import { useWallpaperInk } from "../../src/app/hooks/useWallpaperInk";
import { transparencyToGlassAlphaScale } from "../../src/features/settings";
import { createSyntheticSettingsPort } from "../../preview/scenarios/settings";
import { addStylesheets } from "./stylesheet-helpers";

const at = (transparency: number) => transparencyToGlassAlphaScale(transparency);
const pixels = (...greys: number[]) => greys.flatMap((grey) => [grey, grey, grey, 255]);
const DARK = meanLuminance(pixels(40));
const LIGHT = meanLuminance(pixels(235));
const DEFAULT_WALL = 0.79;

const read = (file: string) => fs.readFileSync(path.resolve(import.meta.dirname, "../../src", file), "utf8");
/** jsdom does not evaluate the media queries around the two parts; the rules inside are what counts here. */
const inkRules = () => read("components/styles/components/wallpaper-ink.css").replaceAll("\r\n", "\n")
  .replace(/^@media \(prefers-reduced-transparency[^{]*\{\n([\s\S]*?)^\}/gm, "$1");

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe("UI-74 the ink that fits what is behind the text", () => {
  it("ui74_mean_luminance_is_relative_luminance", () => {
    expect(meanLuminance(pixels(0))).toBe(0);
    expect(meanLuminance(pixels(255))).toBeCloseTo(1, 5);
    expect(meanLuminance(pixels(0, 255))).toBeCloseTo(0.5, 5);
    expect(meanLuminance([0, 255, 0, 255])).toBeCloseTo(0.7152, 4);
  });

  it("ui74_dark_light_and_mixed_wallpaper_on_page_and_clear_panel", () => {
    expect(wallInks(DARK, 100, at(100))).toMatchObject({ page: "light", panel: "light" });
    expect(wallInks(LIGHT, 100, at(100))).toMatchObject({ page: "dark", panel: "dark" });
    expect(wallInks(meanLuminance(pixels(30, 30, 30, 200)), 100, at(100)).page).toBe("light");
    expect(wallInks(meanLuminance(pixels(30, 200, 200, 200)), 100, at(100)).page).toBe("dark");
  });

  it("ui74_brightness_multiplies_the_wallpaper", () => {
    expect(wallInks(DEFAULT_WALL, 60, at(100)).page).toBe("light");
    expect(wallInks(DEFAULT_WALL, 100, at(100)).page).toBe("dark");
    expect(wallInks(DEFAULT_WALL, 120, at(100)).page).toBe("dark");
    expect(wallInks(DARK, 120, at(100)).page).toBe("light");
  });

  it("ui74_transparency_decides_the_panel_ink_and_leaves_the_page_ink_alone", () => {
    // Dense panels carry their normal inks, so nothing is switched there.
    expect(wallInks(DARK, 100, at(0))).toMatchObject({ page: "light", panel: null });
    expect(wallInks(DARK, 100, at(50))).toMatchObject({ page: "light", panel: null });
    expect(wallInks(DARK, 100, at(60))).toMatchObject({ page: "light", panel: "dark" });
    expect(wallInks(DARK, 100, at(100))).toMatchObject({ page: "light", panel: "light" });
  });

  it("ui74_no_sample_or_unreadable_wallpaper_means_dark_ink", () => {
    for (const transparency of [0, 50, 100]) {
      for (const brightness of [60, 120]) {
        const inks = wallInks(null, brightness, at(transparency));
        expect(inks.page).toBe("dark");
        expect(inks.panel).toBe(transparency === 100 ? "dark" : null);
      }
    }
  });

  it("ui74_panel_alpha_runs_from_dense_to_nothing_and_matches_the_token", () => {
    expect(contentPanelWhite(at(0))).toBe(0.98);
    expect(contentPanelWhite(at(50))).toBeCloseTo(0.86, 3);
    expect(contentPanelWhite(at(100))).toBe(0);
    const tokens = fs.readFileSync(path.resolve(import.meta.dirname, "../../src/components/styles/tokens.css"), "utf8");
    expect(tokens).toContain("--surface-content-panel-bg: rgb(255 255 255 / clamp(0, calc(1.3231 * (var(--glass-alpha-scale) - 0.35)), 0.98));");
    expect(tokens).toContain("--content-panel-presence: clamp(0, calc((var(--glass-alpha-scale) - 0.35) / 0.65), 1);");
  });
});

function fakeWallpapers(greys: Record<string, number>) {
  let drawn = 0;
  const loaded: { src: string; crossOrigin: string | null }[] = [];
  vi.stubGlobal("Image", class {
    src = "";
    crossOrigin: string | null = null;
    decode() {
      loaded.push(this);
      return this.src in greys ? Promise.resolve() : Promise.reject(new Error("unreadable"));
    }
  });
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue({
    fillRect() {},
    drawImage(image: { src: string }) { drawn = greys[image.src]!; },
    getImageData: () => ({ data: pixels(drawn) }),
  } as unknown as never);
  return loaded;
}

describe("UI-74 one sample per wallpaper", () => {
  const Probe = ({ src, brightness = 100, scale = 0.35 }: { src: string; brightness?: number; scale?: number }) => {
    useWallpaperInk(src, brightness, scale);
    return null;
  };
  const flush = () => act(async () => { await Promise.resolve(); await Promise.resolve(); });
  const ink = () => [document.documentElement.getAttribute("data-page-ink"), document.documentElement.getAttribute("data-panel-ink")];

  it("ui74_reads_the_image_once_and_never_on_a_slider_step", async () => {
    const loaded = fakeWallpapers({ "dark.webp": 40, "light.webp": 235 });
    const view = render(<Probe src="dark.webp" />);
    expect(ink(), "dark until the sample is there").toEqual(["dark", "dark"]);
    await flush();
    expect(ink()).toEqual(["light", "light"]);
    expect(loaded[0]!.crossOrigin).toBe("anonymous");

    for (const [brightness, scale] of [[60, 0.35], [120, 0.5], [100, 1], [100, 1.6]] as const) {
      view.rerender(<Probe src="dark.webp" brightness={brightness} scale={scale} />);
      await flush();
    }
    expect(loaded).toHaveLength(1);
    expect(ink(), "a dense panel has no attribute").toEqual(["light", null]);

    view.rerender(<Probe src="light.webp" />);
    await flush();
    expect(loaded).toHaveLength(2);
    expect(ink()).toEqual(["dark", "dark"]);
    view.unmount();
    expect(ink()).toEqual([null, null]);
  });

  it("ui74_unreadable_image_goes_back_to_dark_ink", async () => {
    fakeWallpapers({ "dark.webp": 40 });
    const view = render(<Probe src="dark.webp" />);
    await flush();
    expect(ink()).toEqual(["light", "light"]);
    view.rerender(<Probe src="blocked.webp" />);
    await flush();
    expect(ink()).toEqual(["dark", "dark"]);
  });
});

describe("UI-74 which text takes the ink", () => {
  it("ui74_bare_text_switches_and_text_on_cards_keeps_its_ink", () => {
    const removeStyles = addStylesheets("components/styles/components/shell.css");
    const style = document.head.appendChild(document.createElement("style"));
    style.textContent = inkRules();
    const root = document.documentElement;
    try {
      const { container } = render(
        <div className="mp-scroll-wrap">
          <h1 className="mp-page-title" />
          <div className="mp-list-panel"><p className="mp-empty-title" /></div>
          <div className="mp-content-panel">
            <p className="mp-empty-desc" />
            <div className="mp-work-poster-copy"><button className="mp-work-poster-title" /></div>
            <div className="mp-notice-card"><button className="mp-btn--ghost" /></div>
          </div>
        </div>,
      );
      const has = (selector: string) => getComputedStyle(container.querySelector(selector)!).color === "rgb(255, 255, 255)";
      root.setAttribute("data-page-ink", "light");
      expect(has(".mp-page-title")).toBe(true);
      expect(has(".mp-list-panel .mp-empty-title")).toBe(false);
      expect(has(".mp-empty-desc"), "a dense panel keeps its inks over any page ink").toBe(false);
      root.setAttribute("data-panel-ink", "light");
      expect(has(".mp-empty-desc")).toBe(true);
      expect(has(".mp-btn--ghost")).toBe(false);
      const shadow = (selector: string) => getComputedStyle(container.querySelector(selector)!).textShadow;
      expect(shadow(".mp-work-poster-title"), "a button inherits no shadow by itself").toMatch(/\d+px/);
      expect(shadow(".mp-btn--ghost")).not.toMatch(/\d+px/);
      root.setAttribute("data-high-contrast", "true");
      expect(has(".mp-empty-desc"), "the panel is opaque under high contrast").toBe(false);
      root.setAttribute("data-reduced-transparency", "true");
      expect(has(".mp-page-title")).toBe(false);
    } finally {
      for (const name of ["data-page-ink", "data-panel-ink", "data-high-contrast", "data-reduced-transparency"]) root.removeAttribute(name);
      style.remove();
      removeStyles();
    }
  });
});

describe("UI-80 the ink on glass", () => {
  const MIXED = meanLuminance(pixels(30, 200));
  const glass = (wall: number | null, brightness: number, transparency: number) => {
    const { glass: frame, card, panelCard } = wallInks(wall, brightness, at(transparency));
    return [frame, card, panelCard];
  };

  it("ui80_clear_glass_takes_the_ink_of_the_wallpaper_and_dense_glass_keeps_its_own", () => {
    expect(glass(DARK, 100, 100)).toEqual(["light", "light", "light"]);
    expect(glass(LIGHT, 100, 100), "clear cards have one full ink").toEqual([null, "dark", "dark"]);
    expect(glass(MIXED, 100, 100)).toEqual(["dark", "dark", "dark"]);
    // The frame is thinner than a card, so it changes first.
    expect(glass(DARK, 100, 50)).toEqual(["light", null, null]);
    expect(glass(LIGHT, 100, 50)).toEqual([null, null, null]);
    expect(glass(MIXED, 100, 50)).toEqual(["dark", null, null]);
    for (const wall of [DARK, MIXED, LIGHT]) expect(glass(wall, 100, 0).slice(1)).toEqual([null, null]);
    expect(glass(null, 100, 100), "no sample: as over a white wall").toEqual([null, "dark", "dark"]);
  });

  it("ui80_brightness_counts_for_glass_too", () => {
    expect([60, 100, 120].map((brightness) => glass(DEFAULT_WALL, brightness, 100)[0])).toEqual(["dark", null, null]);
    expect([60, 100, 120].map((brightness) => glass(MIXED, brightness, 100)[0])).toEqual(["light", "dark", "dark"]);
    expect([60, 100, 120].map((brightness) => glass(DARK, brightness, 100)[0])).toEqual(["light", "light", "light"]);
  });

  it("ui80_dark_or_normal_ink_is_only_chosen_where_it_is_readable", () => {
    const linear = (grey: number) => (grey <= 0.04045 ? grey / 12.92 : ((grey + 0.055) / 1.055) ** 2.4);
    for (let grey = 0; grey <= 255; grey += 15) {
      for (const brightness of [60, 100, 120]) {
        for (const transparency of [0, 25, 50, 75, 100]) {
          const scale = at(transparency);
          const wall = Math.min(1, (grey / 255) * (brightness / 100));
          const panel = contentPanelWhite(scale) + (1 - contentPanelWhite(scale)) * wall;
          const grounds = [[thinGlassWhite(scale), wall], [cardWhite(scale), wall], [cardWhite(scale), panel]] as const;
          glass(meanLuminance(pixels(grey)), brightness, transparency).forEach((ink, index) => {
            const [white, under] = grounds[index]!;
            const ground = linear(white + (1 - white) * under) + 0.05;
            const where = `surface ${index} grey ${grey} brightness ${brightness} transparency ${transparency}`;
            if (ink === null) expect(ground / (0.1195 + 0.05), where).toBeGreaterThanOrEqual(4.5);
            if (ink === "dark") expect(ground / (0.0152 + 0.05), where).toBeGreaterThanOrEqual(4.5);
            if (ink === "light") expect(ground / (0.0152 + 0.05), where).toBeLessThan(4.5);
          });
        }
      }
    }
  });

  it("ui80_the_shares_of_white_match_the_tokens", () => {
    const tokens = read("components/styles/tokens.css");
    expect(tokens).toContain("--glass-alpha: clamp(0, calc(0.42 * var(--glass-opacity-eff) * var(--glass-alpha-scale)), 0.98);");
    expect(tokens).toContain("--surface-content-bg: rgb(255 255 255 / max(0.30, min(0.98, calc(0.86 * var(--glass-alpha-scale)))));");
    expect(tokens).toContain("--surface-card-bg: rgb(255 255 255 / max(0.30, min(0.98, calc(0.86 * var(--glass-alpha-scale)))));");
    expect([thinGlassWhite(1), cardWhite(1), cardWhite(0.1), cardWhite(9)]).toEqual([0.42, 0.86, 0.3, 0.98]);
  });

  function withInk(check: (root: HTMLElement, container: HTMLElement) => void) {
    const removeStyles = addStylesheets("components/styles/components/shell.css");
    const style = document.head.appendChild(document.createElement("style"));
    style.textContent = inkRules();
    const root = document.documentElement;
    try {
      const { container } = render(
        <div>
          <aside className="mp-sidebar"><button className="mp-nav-item" /></aside>
          <header className="mp-toolbar"><button className="mp-btn mp-btn--secondary" /></header>
          <div className="mp-scroll-wrap">
            <article className="mp-file-card"><p className="mp-card-name" /></article>
            <main className="mp-content-panel">
              <button className="mp-lib-actor" /><div className="mp-lib-tag-row" /><button className="mp-lib-copy" />
              <nav className="mp-lib-trail" /><nav className="mp-collection-breadcrumb" /><button className="mp-icon-button--glass" />
              <button className="mp-collection-show-tree" />
              <section className="mp-scrape-incomplete"><p className="mp-reason" /></section>
            </main>
          </div>
        </div>,
      );
      check(root, container);
    } finally {
      setInkAttributes(root, null);
      for (const name of ["data-high-contrast", "data-reduced-transparency"]) root.removeAttribute(name);
      style.remove();
      removeStyles();
    }
  }
  const token = (container: HTMLElement, selector: string, name: string) =>
    getComputedStyle(container.querySelector(selector)!).getPropertyValue(name).trim().toLowerCase();

  it("ui80_glass_switches_with_its_own_attribute_and_a_light_control_on_it_does_not", () => {
    withInk((root, container) => {
      const ink = (selector: string) => token(container, selector, "--color-ink-primary");
      const surfaces = [".mp-sidebar", ".mp-toolbar", ".mp-file-card", ".mp-scrape-incomplete"];
      const plain = ink(".mp-btn--secondary");
      expect(surfaces.map(ink)).toEqual(surfaces.map(() => plain));
      setInkAttributes(root, { page: "light", panel: "light", glass: "light", card: null, panelCard: null });
      expect(surfaces.map(ink), "only the frame").toEqual(["#ffffff", "#ffffff", plain, plain]);
      setInkAttributes(root, { page: "light", panel: "light", glass: "light", card: "light", panelCard: "light" });
      expect(surfaces.map(ink)).toEqual(surfaces.map(() => "#ffffff"));
      expect(ink(".mp-btn--secondary"), "a white button in the toolbar").toBe(plain);
      for (const name of ["data-high-contrast", "data-reduced-transparency"]) {
        root.setAttribute(name, "true");
        expect(surfaces.map(ink), name).toEqual(surfaces.map(() => ink(".mp-btn--secondary")));
        expect(ink(".mp-sidebar"), name).not.toBe("#ffffff");
        root.removeAttribute(name);
      }
    });
  });

  it("ui82_hover_and_focus_under_light_ink_paint_no_light_ground", () => {
    withInk((root, container) => {
      const taking = [".mp-lib-actor", ".mp-lib-tag-row", ".mp-lib-copy", ".mp-lib-trail", ".mp-collection-breadcrumb", ".mp-icon-button--glass"];
      const grounds = (selector: string) => ["--surface-card-hover-bg", "--surface-secondary-btn-bg"].map((name) => token(container, selector, name));
      const plain = grounds(".mp-lib-actor");
      const light = token(container, ".mp-content-panel", "--wall-ink-light-hover");
      setInkAttributes(root, wallInks(DARK, 100, at(100)));
      for (const selector of taking) expect(grounds(selector), selector).toEqual([light, light]);
      expect(getComputedStyle(container.querySelector(".mp-collection-show-tree")!).color, "a card of its own").not.toBe("rgb(255, 255, 255)");
      setInkAttributes(root, wallInks(LIGHT, 100, at(100)));
      for (const selector of taking) expect(grounds(selector), selector).toEqual(plain);
    });
  });

  it("ui82_the_app_itself_sets_the_ink_of_its_wallpaper", async () => {
    fakeWallpapers({ "dark.webp": 40 });
    const base = createSyntheticSettingsPort("default");
    const port: typeof base = {
      ...base,
      async get(input) {
        const snapshot = await base.get(input);
        snapshot.summary.values["appearance.wallpaper"] = { kind: "custom", token: "dark", displayName: "dark", previewUrl: "dark.webp" };
        snapshot.summary.values["appearance.transparency"] = 100;
        return snapshot;
      },
    };
    const publishFeedback = vi.fn();
    const App = () => {
      usePreferences({ sessionId: "s1", settingsPort: port, publishFeedback });
      return null;
    };
    const view = render(<App />);
    const root = document.documentElement;
    await waitFor(() => expect(root.getAttribute("data-page-ink")).toBe("light"));
    await waitFor(() => expect(root.getAttribute("data-glass-ink")).toBe("light"));
    view.unmount();
    expect(root.hasAttribute("data-page-ink")).toBe(false);
  });
});
