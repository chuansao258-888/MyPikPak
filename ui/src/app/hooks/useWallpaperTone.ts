import { useEffect } from "react";
import {
  applyWallTone,
  computeSidebarRegion,
  readGlassAlpha,
  readWallImageOpacity,
  readWallSolidRgb,
  renderWallpaperRgb,
  resolveWallTone,
  sampleImageRgb,
  sampleRegionRgb,
  type Rgb,
} from "../wallpaperTone";
import { isWallpaperProtocolSrc } from "../../components/wallpaperCrossOrigin";

export interface UseWallpaperToneOptions {
  wallpaperSrc: string;
  brightness: number;
  transparency: number;
}

const WALLPAPER_IMAGE_SELECTOR = ".mp-wallpaper-img";
const SIDEBAR_SELECTOR = ".mp-sidebar";
const RESIZE_DEBOUNCE_MS = 150;

export function useWallpaperTone({ wallpaperSrc, brightness, transparency }: UseWallpaperToneOptions): void {
  useEffect(() => {
    const root = document.documentElement;
    let cancelled = false;
    let warned = false;
    let resizeTimer: ReturnType<typeof setTimeout> | null = null;

    const evaluate = (image: HTMLImageElement | null): void => {
      if (cancelled) return;
      let sampled: Rgb | null = null;
      if (image) {
        const sidebar = document.querySelector(SIDEBAR_SELECTOR);
        const region = computeSidebarRegion(image, sidebar);
        sampled = region
          ? sampleRegionRgb(image, region.sx, region.sy, region.sw, region.sh)
          : sampleImageRgb(image);
        if (!sampled && isWallpaperProtocolSrc(wallpaperSrc) && !warned) {
          warned = true;
          console.warn("[UIA-R14] wallpaper sampling failed for protocol source:", wallpaperSrc);
        }
      }
      const wallpaperRgb = sampled
        ? renderWallpaperRgb(sampled, brightness, readWallImageOpacity(root), readWallSolidRgb())
        : readWallSolidRgb();
      applyWallTone(root, resolveWallTone({
        wallpaperRgb,
        glassAlpha: readGlassAlpha(root),
        glassThin: root.getAttribute("data-glass-thin") === "true",
      }));
    };

    const debouncedEvaluate = (): void => {
      if (resizeTimer) clearTimeout(resizeTimer);
      resizeTimer = setTimeout(() => {
        evaluate(document.querySelector<HTMLImageElement>(WALLPAPER_IMAGE_SELECTOR));
      }, RESIZE_DEBOUNCE_MS);
    };

    evaluate(document.querySelector<HTMLImageElement>(WALLPAPER_IMAGE_SELECTOR));

    const onLoad = (event: Event): void => {
      const target = event.target;
      if (target instanceof HTMLImageElement && target.classList.contains("mp-wallpaper-img")) {
        warned = false;
        evaluate(target);
      }
    };
    document.addEventListener("load", onLoad, true);
    window.addEventListener("resize", debouncedEvaluate);

    const sidebar = document.querySelector(SIDEBAR_SELECTOR);
    const observer = sidebar && typeof ResizeObserver !== "undefined"
      ? new ResizeObserver(debouncedEvaluate)
      : null;
    if (observer && sidebar) observer.observe(sidebar);

    return () => {
      cancelled = true;
      if (resizeTimer) clearTimeout(resizeTimer);
      document.removeEventListener("load", onLoad, true);
      window.removeEventListener("resize", debouncedEvaluate);
      observer?.disconnect();
    };
  }, [wallpaperSrc, brightness, transparency]);
}

export type { Rgb };
