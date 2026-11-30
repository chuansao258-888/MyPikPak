import { useEffect, useRef, useState } from "react";
import { zhCN } from "../../../locales/zh-CN";
import type { PlayerPhase } from "../state/types";

interface PlayerLoadingCoverProps {
  phase: PlayerPhase;
  onCoverHidden?: () => void;
}

export function PlayerLoadingCover({ phase, onCoverHidden }: PlayerLoadingCoverProps) {
  const [visible, setVisible] = useState(phase === "loading" || phase === "buffering");
  const leaveTimerRef = useRef<number | null>(null);
  const loadingRef = useRef(phase === "loading");
  const coverHiddenRef = useRef(onCoverHidden);
  coverHiddenRef.current = onCoverHidden;

  useEffect(() => {
    const wasLoading = loadingRef.current;
    loadingRef.current = phase === "loading";
    // M8-R96 A / R98b F1: the session reports `Loading` until the player's
    // first restart, so this loading→started transition is the real moment
    // the cover goes away; that is when `cover_hidden` is announced.
    if (wasLoading && phase !== "loading") {
      coverHiddenRef.current?.();
    }
    if (phase === "loading" || phase === "buffering") {
      if (leaveTimerRef.current !== null) window.clearTimeout(leaveTimerRef.current);
      setVisible(true);
      return;
    }
    leaveTimerRef.current = window.setTimeout(() => setVisible(false), 160);
    return () => {
      if (leaveTimerRef.current !== null) window.clearTimeout(leaveTimerRef.current);
    };
  }, [phase]);

  if (!visible) return null;
  const loading = phase === "loading";
  return (
    <div className={`mp-player-loading-cover${loading ? " mp-player-loading-cover--loading" : " mp-player-loading-cover--buffering"}${phase === "playing" || phase === "paused" ? " mp-player-loading-cover--leaving" : ""}`}>
      <div className="mp-player-loading-status" role="status" aria-label={zhCN.player.loading}>
        <span className="mp-player-loading-ring" aria-hidden="true" />
        <span>{zhCN.player.loading}</span>
      </div>
    </div>
  );
}
