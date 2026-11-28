import { useEffect, useRef, useState } from "react";
import { Icon } from "../../../components";
import { zhCN } from "../../../locales/zh-CN";
import type { FilmItem, PlaybackPort, PlaybackSessionKey } from "../../viewer";
import type { PlayerPhase } from "../state/types";

interface PlayerLoadingCoverProps {
  port: PlaybackPort;
  sessionId: string;
  sessionKey: PlaybackSessionKey | null;
  item: FilmItem | undefined;
  phase: PlayerPhase;
  onReady: () => void;
}

export function PlayerLoadingCover({ port, sessionId, sessionKey, item, phase, onReady }: PlayerLoadingCoverProps) {
  const [posterUrl, setPosterUrl] = useState<string | null>(null);
  const [visible, setVisible] = useState(phase === "loading" || phase === "buffering");
  const leaveTimerRef = useRef<number | null>(null);

  useEffect(() => {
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

  useEffect(() => {
    if (!sessionKey || !item || item.category !== "video") {
      setPosterUrl(null);
      onReady();
      return;
    }
    let cancelled = false;
    let blobUrl: string | null = null;
    void port.readThumbnail({ key: sessionKey, entryId: item.entryId, expectedSessionId: sessionId })
      .then((thumbnail) => {
        blobUrl = thumbnail.blobUrl;
        if (cancelled) {
          port.release?.(thumbnail.blobUrl);
          return;
        }
        setPosterUrl(thumbnail.blobUrl);
      })
      .catch(() => onReady());
    return () => {
      cancelled = true;
      setPosterUrl(null);
      if (blobUrl) port.release?.(blobUrl);
    };
  }, [item?.category, item?.entryId, onReady, port, sessionId, sessionKey?.generation, sessionKey?.playbackId, sessionKey?.windowId]);

  if (!visible) return null;
  const loading = phase === "loading";
  return (
    <div className={`mp-player-loading-cover${loading ? "" : " mp-player-loading-cover--buffering"}${phase === "playing" || phase === "paused" ? " mp-player-loading-cover--leaving" : ""}`}>
      {loading && posterUrl ? (
        <img
          className="mp-player-loading-poster"
          src={posterUrl}
          alt=""
          onLoad={(event) => {
            const image = event.currentTarget;
            const decoded = typeof image.decode === "function" ? image.decode() : Promise.resolve();
            void decoded.catch(() => undefined).finally(onReady);
          }}
          onError={onReady}
        />
      ) : null}
      <div className="mp-player-loading-status" role="status" aria-label={zhCN.player.loading}>
        <Icon name="refresh" size={22} />
        <span>{zhCN.player.loading}</span>
      </div>
    </div>
  );
}
