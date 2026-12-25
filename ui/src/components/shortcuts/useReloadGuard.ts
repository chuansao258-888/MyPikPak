import { useShortcut } from "./useShortcut";

const RELOAD_CHORDS = ["F5", "ctrl+F5", "shift+F5", "mod+r", "mod+shift+r"] as const;

/**
 * KBD-4: a reload chord never reloads the web view, whatever has the focus and even where no page
 * is open (login, clipboard window). F5 and Ctrl+R reach the page first and refresh it there.
 */
export function useReloadGuard(): void {
  useShortcut("app.reload-guard", RELOAD_CHORDS, () => undefined, { scope: "fallback", allowInEditable: true, repeat: true });
}
