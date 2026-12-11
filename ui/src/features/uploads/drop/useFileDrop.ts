import { useEffect, useState } from "react";
import type { UploadCandidate } from "../state/types";

export type UploadDragPhase = "over" | "leave";

export interface UploadDroppedEvent {
  dropId: string;
  error?: unknown;
}

export interface DropPort {
  subscribeUploadDrag(onPhase: (phase: UploadDragPhase) => void): () => void;
  subscribeUploadDropped(onDropped: (event: UploadDroppedEvent) => void): () => void;
  takeDroppedSources(input: { expectedSessionId: string; dropId: string }):
    Promise<{ cancelled: boolean; candidates: UploadCandidate[] }>;
}

interface UseFileDropOptions {
  dropPort?: DropPort;
  /** TRF-DD01: the host page decides when the drop surface is on screen. */
  active: boolean;
  onDropped: (event: UploadDroppedEvent) => void;
}

/**
 * TRF-DD01/DD04: overlay visibility comes ONLY from the native drop events.
 * Internal HTML5 row drags (dragstart/dragover in the webview) never reach
 * this port, so they can never show the overlay (UPL-PR-9).
 */
export function useFileDrop({ dropPort, active, onDropped }: UseFileDropOptions) {
  const [dragOver, setDragOver] = useState(false);
  useEffect(() => {
    if (!dropPort || !active) {
      setDragOver(false);
      return undefined;
    }
    const stopDrag = dropPort.subscribeUploadDrag((phase) => setDragOver(phase === "over"));
    const stopDropped = dropPort.subscribeUploadDropped(onDropped);
    return () => {
      stopDrag();
      stopDropped();
    };
  }, [dropPort, active, onDropped]);
  return { dragOver };
}
