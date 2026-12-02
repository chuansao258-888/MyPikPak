import paperLayers from "./wallpaper-paper-layers.webp";
import iridescentWaves from "./wallpaper-iridescent-waves.webp";
import washiGold from "./wallpaper-washi-gold.webp";
import pastelSketch from "./wallpaper-pastel-sketch.webp";
import paperHills from "./wallpaper-paper-hills.webp";

export type BuiltinWallpaperId =
  | "iridescent-waves"
  | "washi-gold"
  | "pastel-sketch"
  | "paper-hills";

export const BUILTIN_WALLPAPERS: readonly { id: BuiltinWallpaperId; src: string }[] = [
  { id: "iridescent-waves", src: iridescentWaves },
  { id: "washi-gold", src: washiGold },
  { id: "pastel-sketch", src: pastelSketch },
  { id: "paper-hills", src: paperHills },
];

export function resolveBuiltinWallpaper(id: string): string {
  return BUILTIN_WALLPAPERS.find((item) => item.id === id)?.src ?? paperLayers;
}

export default paperLayers;
