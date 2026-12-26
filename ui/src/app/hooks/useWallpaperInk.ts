import { useEffect, useState } from "react";
import { sampleWallpaper, setInkAttributes, wallInks } from "../appearance/wallpaperInk";

/** UI-74 / UI-80: reads a wallpaper once and keeps the ink attributes on the root (wallpaper-ink.css). */
export function useWallpaperInk(src: string, brightness: number, glassAlphaScale: number): void {
  const [luminance, setLuminance] = useState<number | null>(null);

  useEffect(() => {
    let current = true;
    void sampleWallpaper(src).then((value) => {
      if (current) setLuminance(value);
    });
    return () => {
      current = false;
    };
  }, [src]);

  useEffect(() => {
    setInkAttributes(document.documentElement, wallInks(luminance, brightness, glassAlphaScale));
  }, [luminance, brightness, glassAlphaScale]);
  useEffect(() => () => setInkAttributes(document.documentElement, null), []);
}
