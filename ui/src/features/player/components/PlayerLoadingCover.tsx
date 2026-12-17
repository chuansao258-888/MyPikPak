import { useEffect, useRef, useState } from "react";
import { Thumb } from "../../../components/Thumb";
import { zhCN } from "../../../locales/zh-CN";
import type { PlayerPhase } from "../state/types";

interface PlayerLoadingCoverProps {
  phase: PlayerPhase;
  // VWR-B16: a switch click forces the cover in the same render, before the
  // control IPC has settled.
  forcedVisible?: boolean;
  posterUrl?: string | null;
  onCoverHidden?: () => void;
}

export function PlayerLoadingCover({ phase, forcedVisible = false, posterUrl = null, onCoverHidden }: PlayerLoadingCoverProps) {
  const [visible, setVisible] = useState(phase === "loading" || phase === "buffering" || forcedVisible);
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
    if (forcedVisible) return;
    leaveTimerRef.current = window.setTimeout(() => setVisible(false), 160);
    return () => {
      if (leaveTimerRef.current !== null) window.clearTimeout(leaveTimerRef.current);
    };
  }, [phase, forcedVisible]);

  // Visibility itself is derived from forcedVisible in the render below (no
  // effect-driven first show); this latch only lets a forced cover leave
  // through the same 160 ms fade as a phase-driven one.
  useEffect(() => {
    if (forcedVisible && !visible) setVisible(true);
  }, [forcedVisible, visible]);

  if (!visible && !forcedVisible) return null;
  const loading = phase === "loading" || (forcedVisible && phase !== "buffering");
  const leaving = !loading && !forcedVisible && (phase === "playing" || phase === "paused");
  return (
    <div className={`mp-player-loading-cover${loading ? " mp-player-loading-cover--loading" : " mp-player-loading-cover--buffering"}${leaving ? " mp-player-loading-cover--leaving" : ""}`}>
      {loading && posterUrl ? (
        <Thumb className="mp-player-loading-cover-poster" src={posterUrl} fade={false} loading="eager" />
      ) : null}
      <div className="mp-player-loading-status" role="status" aria-label={zhCN.player.loading}>
        <span className="mp-player-loading-ring" aria-hidden="true" />
        <span>{zhCN.player.loading}</span>
      </div>
    </div>
  );
}
