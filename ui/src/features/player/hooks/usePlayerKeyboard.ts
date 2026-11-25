import { useEffect, type RefObject } from "react";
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
  useEffect(() => {
    const handleKeyDown = (event: KeyboardEvent) => {
      revealControls();
      const target = event.target as HTMLElement | null;
      if (
        target &&
        (target.tagName === "INPUT" ||
          target.tagName === "TEXTAREA" ||
          target.tagName === "SELECT" ||
          target.isContentEditable)
      ) {
        return;
      }

      if (moreMenuOpen || activeMenu !== null || externalDialogOpen) {
        if (event.key === "Escape" && moreMenuOpen) {
          event.preventDefault();
          setMoreMenuOpen(false);
          moreBtnRef.current?.focus();
        }
        return;
      }

      if ((event.key === " " || event.key === "Enter") && isFocusedInteractiveControl(target)) {
        return;
      }

      switch (event.key) {
        case " ":
        case "k":
        case "K":
          event.preventDefault();
          togglePlayPause();
          break;
        case "ArrowLeft":
          event.preventDefault();
          seekBy(-5000);
          break;
        case "ArrowRight":
          event.preventDefault();
          seekBy(5000);
          break;
        case "j":
        case "J":
          event.preventDefault();
          seekBy(-10_000);
          break;
        case "l":
        case "L":
          event.preventDefault();
          seekBy(10_000);
          break;
        case "ArrowUp":
          if (playerState.volume !== null) {
            event.preventDefault();
            setVolume(playerState.volume + 5, playerState.muted);
          }
          break;
        case "ArrowDown":
          if (playerState.volume !== null) {
            event.preventDefault();
            setVolume(playerState.volume - 5, playerState.muted);
          }
          break;
        case "m":
        case "M":
          if (playerState.volume !== null) {
            event.preventDefault();
            setVolume(playerState.volume, !playerState.muted);
          }
          break;
        case "Home":
          event.preventDefault();
          seekTo(0);
          break;
        case "End":
          event.preventDefault();
          seekTo(playerState.durationMs);
          break;
        case "f":
        case "F":
          if (hasFullscreen) {
            event.preventDefault();
            setFullscreen(!playerState.fullscreen);
          }
          break;
        case "Escape":
          event.preventDefault();
          if (playerState.fullscreen && hasFullscreen) {
            setFullscreen(false);
            fullscreenBtnRef.current?.focus();
          } else {
            closeViewer();
          }
          break;
        default:
          break;
      }
    };

    window.addEventListener("keydown", handleKeyDown);
    return () => window.removeEventListener("keydown", handleKeyDown);
  }, [
    revealControls,
    moreMenuOpen,
    activeMenu,
    externalDialogOpen,
    hasFullscreen,
    moreBtnRef,
    fullscreenBtnRef,
    setMoreMenuOpen,
    togglePlayPause,
    seekTo,
    seekBy,
    setVolume,
    setFullscreen,
    closeViewer,
    playerState.durationMs,
    playerState.volume,
    playerState.muted,
    playerState.fullscreen,
  ]);
}
