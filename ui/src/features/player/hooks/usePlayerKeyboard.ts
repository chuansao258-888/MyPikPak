import type { RefObject } from "react";
import { useShortcut } from "../../../components/shortcuts";
import type { PlayerMenuKind, PlayerState } from "../state/types";

export interface UsePlayerKeyboardOptions {
  playerState: PlayerState;
  moreMenuOpen: boolean;
  activeMenu: PlayerMenuKind;
  externalDialogOpen: boolean;
  hasFullscreen: boolean;
  moreBtnRef: RefObject<HTMLButtonElement | null>;
  fullscreenBtnRef: RefObject<HTMLButtonElement | null>;
  revealControls: () => void;
  setMoreMenuOpen: (open: boolean) => void;
  togglePlayPause: () => void;
  seekTo: (ms: number) => void;
  seekBy: (deltaMs: number) => void;
  setVolume: (volume: number, muted: boolean) => void;
  setFullscreen: (fullscreen: boolean) => void;
  closeViewer: () => void;
}

function isFocusedInteractiveControl(target: HTMLElement | null): boolean {
  if (!target || typeof target.getAttribute !== "function") return false;
  if (target.tagName === "BUTTON" || target.tagName === "A") return true;
  const role = target.getAttribute("role");
  return (
    role === "button" ||
    role === "menuitem" ||
    role === "menuitemradio" ||
    role === "tab" ||
    role === "switch" ||
    role === "radio"
  );
}

export function usePlayerKeyboard({
  playerState,
  moreMenuOpen,
  activeMenu,
  externalDialogOpen,
  hasFullscreen,
  moreBtnRef,
  fullscreenBtnRef,
  revealControls,
  setMoreMenuOpen,
  togglePlayPause,
  seekTo,
  seekBy,
  setVolume,
  setFullscreen,
  closeViewer,
}: UsePlayerKeyboardOptions) {
  const menuOpen = moreMenuOpen || activeMenu !== null || externalDialogOpen;
  const options = { scope: "player" as const, preventDefault: false };

  const bind = (keys: string | readonly string[], id: string, run: (event: KeyboardEvent) => void) => {
    useShortcut(id, keys, (context) => {
      const event = context.event;
      revealControls();
      if (menuOpen) {
        if (event.key === "Escape" && moreMenuOpen) {
          event.preventDefault();
          setMoreMenuOpen(false);
          moreBtnRef.current?.focus();
        }
        return;
      }
      run(event);
    }, options);
  };

  bind([" ", "k"], "player.play-pause", (event) => {
    if (event.key === " " && isFocusedInteractiveControl(event.target as HTMLElement | null)) return;
    event.preventDefault();
    togglePlayPause();
  });
  bind("ArrowLeft", "player.seek-left", (event) => {
    event.preventDefault();
    seekBy(-5000);
  });
  bind("ArrowRight", "player.seek-right", (event) => {
    event.preventDefault();
    seekBy(5000);
  });
  bind("j", "player.seek-back-10", (event) => {
    event.preventDefault();
    seekBy(-10_000);
  });
  bind("l", "player.seek-forward-10", (event) => {
    event.preventDefault();
    seekBy(10_000);
  });
  bind("ArrowUp", "player.volume-up", (event) => {
    if (playerState.volume === null) return;
    event.preventDefault();
    setVolume(playerState.volume + 5, playerState.muted);
  });
  bind("ArrowDown", "player.volume-down", (event) => {
    if (playerState.volume === null) return;
    event.preventDefault();
    setVolume(playerState.volume - 5, playerState.muted);
  });
  bind("m", "player.mute", (event) => {
    if (playerState.volume === null) return;
    event.preventDefault();
    setVolume(playerState.volume, !playerState.muted);
  });
  bind("Home", "player.seek-start", (event) => {
    event.preventDefault();
    seekTo(0);
  });
  bind("End", "player.seek-end", (event) => {
    event.preventDefault();
    seekTo(playerState.durationMs);
  });
  bind("f", "player.fullscreen", (event) => {
    if (!hasFullscreen) return;
    event.preventDefault();
    setFullscreen(!playerState.fullscreen);
  });
  bind("Escape", "player.escape", (event) => {
    event.preventDefault();
    if (playerState.fullscreen && hasFullscreen) {
      setFullscreen(false);
      fullscreenBtnRef.current?.focus();
    } else {
      closeViewer();
    }
  });
}
