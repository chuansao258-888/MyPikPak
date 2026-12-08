const PROTOCOL_PREFIXES = [
  "http://mypikpak-wallpaper.localhost/",
  "mypikpak-wallpaper://",
] as const;

export function isWallpaperProtocolSrc(src: string): boolean {
  return PROTOCOL_PREFIXES.some((p) => src.startsWith(p));
}
