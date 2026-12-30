import { useEffect, useRef, useState } from "react";
import type { UploadCandidate } from "../state/types";

export type UploadDragPhase = "over" | "leave" | "drop";

export interface UploadDragEvent {
  phase: UploadDragPhase;
  dropToken?: string;
}

export interface UploadDroppedEvent {
  dropId: string;
  dropToken: string;
  error?: unknown;
}

export interface DropPort {
  subscribeUploadDrag(onEvent: (event: UploadDragEvent) => void): () => void;
  subscribeUploadDropped(onDropped: (event: UploadDroppedEvent) => void): () => void;
  takeDroppedSources(input: { expectedSessionId: string; dropId: string }):
    Promise<{ cancelled: boolean; candidates: UploadCandidate[] }>;
}

interface UseFileDropOptions {
  dropPort?: DropPort;
  /** TRF-DD01: the host page decides when the drop surface is on screen. */
  active: boolean;
  /** LC-134: called synchronously on phase `drop` with the host's token. */
  onDrop?: (dropToken: string) => void;
}

/**
 * TRF-DD01/DD04: overlay visibility comes ONLY from the native drop events.
 * Internal HTML5 row drags (dragstart/dragover in the webview) never reach
 * this port, so they can never show the overlay (UPL-PR-9).
 */
export function useFileDrop({ dropPort, active, onDrop }: UseFileDropOptions) {
  const [dragOver, setDragOver] = useState(false);
  const onDropRef = useRef(onDrop);
  onDropRef.current = onDrop;
  useEffect(() => {
    if (!dropPort || !active) {
      setDragOver(false);
      return undefined;
    }
    const stopDrag = dropPort.subscribeUploadDrag((event) => {
      if (event.phase === "over") {
        setDragOver(true);
        return;
      }
      setDragOver(false);
      if (event.phase === "drop" && event.dropToken) {
        onDropRef.current?.(event.dropToken);
      }
    });
    return () => {
      stopDrag();
    };
  }, [dropPort, active]);
  return { dragOver };
}
