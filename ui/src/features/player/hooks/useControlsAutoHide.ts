import { useCallback, useEffect, useRef, useState } from "react";
import type { PlayerPhase } from "../state/types";

export const AUTO_HIDE_DELAY_MS = 1200;

export interface UseControlsAutoHideOptions {
  phase: PlayerPhase;
  menuOpen: boolean;
  isDragging: boolean;
  /** VWR-B21a: focus handed over by the pointer must not pin the chrome. */
  isPointerOriginated?: () => boolean;
  /** VWR-B21c: runs right before the chrome turns inert, so focus is never left inside it. */
  onBeforeHide?: () => void;
}

export function canAutoHideControls(params: {
  phase: PlayerPhase;
  menuOpen: boolean;
  isDragging: boolean;
  controlsHovered: boolean;
  controlsFocused: boolean;
}): boolean {
  return (
    params.phase === "playing" &&
    !params.menuOpen &&
    !params.isDragging &&
    !params.controlsHovered &&
    !params.controlsFocused
  );
}

export function useControlsAutoHide({
  phase,
  menuOpen,
  isDragging,
  isPointerOriginated,
  onBeforeHide,
}: UseControlsAutoHideOptions) {
  const [controlsHidden, setControlsHidden] = useState(false);
  const [controlsHovered, setControlsHovered] = useState(false);
  const [controlsFocused, setControlsFocused] = useState(false);
  const timerRef = useRef<number | null>(null);

  const clearTimer = useCallback(() => {
    if (timerRef.current !== null) {
      window.clearTimeout(timerRef.current);
      timerRef.current = null;
    }
  }, []);

  const allowed = canAutoHideControls({
    phase,
    menuOpen,
    isDragging,
    controlsHovered,
    controlsFocused,
  });

  const scheduleHide = useCallback(() => {
    clearTimer();
    if (!allowed) return;
    timerRef.current = window.setTimeout(() => {
      timerRef.current = null;
      onBeforeHide?.();
      setControlsHidden(true);
    }, AUTO_HIDE_DELAY_MS);
  }, [allowed, clearTimer, onBeforeHide]);

  const revealControls = useCallback(() => {
    setControlsHidden(false);
    scheduleHide();
  }, [scheduleHide]);

  useEffect(() => {
    if (!allowed) {
      clearTimer();
      setControlsHidden(false);
      return;
    }
    scheduleHide();
    return clearTimer;
  }, [allowed, scheduleHide, clearTimer]);

  const handleControlsPointerEnter = useCallback(() => {
    setControlsHovered(true);
    setControlsHidden(false);
    clearTimer();
  }, [clearTimer]);

  const handleControlsPointerLeave = useCallback(() => {
    setControlsHovered(false);
  }, []);

  const handleControlsFocusCapture = useCallback((target: EventTarget | null, container: HTMLElement | null) => {
    // VWR-B21a: only keyboard focus pins the chrome. Focus the pointer handed to a
    // control, or focus parked back on the picture, keeps the normal idle timer.
    if (target === container || isPointerOriginated?.() === true) {
      setControlsFocused(false);
      revealControls();
      return;
    }
    setControlsFocused(true);
    setControlsHidden(false);
    clearTimer();
  }, [clearTimer, isPointerOriginated, revealControls]);

  const handleControlsBlurCapture = useCallback((relatedTarget: EventTarget | null, container: HTMLElement | null) => {
    if (
      container &&
      relatedTarget instanceof Node &&
      relatedTarget !== container &&
      container.contains(relatedTarget)
    ) {
      return;
    }
    setControlsFocused(false);
  }, []);

  return {
    controlsHidden,
    revealControls,
    handleControlsPointerEnter,
    handleControlsPointerLeave,
    handleControlsFocusCapture,
    handleControlsBlurCapture,
  };
}
