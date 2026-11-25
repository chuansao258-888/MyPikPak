import { useCallback, useEffect, useRef, useState } from "react";
import type { PlayerPhase } from "../state/types";

export const AUTO_HIDE_DELAY_MS = 2500;

export interface UseControlsAutoHideOptions {
  phase: PlayerPhase;
  menuOpen: boolean;
  isDragging: boolean;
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
      setControlsHidden(true);
    }, AUTO_HIDE_DELAY_MS);
  }, [allowed, clearTimer]);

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

  const handleControlsFocusCapture = useCallback(() => {
    setControlsFocused(true);
    setControlsHidden(false);
    clearTimer();
  }, [clearTimer]);

  const handleControlsBlurCapture = useCallback((relatedTarget: EventTarget | null, container: HTMLElement | null) => {
    if (container && relatedTarget instanceof Node && container.contains(relatedTarget)) {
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
