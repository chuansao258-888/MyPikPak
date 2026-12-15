import { useEffect, useRef, useState } from "react";
import type { CloudLinkPreview } from "../../../domain/cloud";

/** The slice of the cloud port the preview needs (FE-AC-09: no ipc import). */
export interface LinkPreviewPort {
  linkPreview?(input: {
    expectedSessionId: string;
    grantId: string;
  }): Promise<CloudLinkPreview>;
}

const EMPTY: CloudLinkPreview = { preview: null, resourceStatus: "ok" };

export interface LinkPreviewState {
  preview: CloudLinkPreview["preview"];
  resourceStatus: CloudLinkPreview["resourceStatus"];
}

/**
 * CLD-PV-2 (R6/R10): exactly one preview call per grant. A result that lands
 * after the card left the confirm phase is dropped — the CLD-01 receipt takes
 * over — and re-renders (including a StrictMode effect replay) never re-request.
 */
export function useLinkPreview({
  grantId,
  sessionId,
  port,
  submitted,
}: {
  grantId: string;
  sessionId: string;
  port?: LinkPreviewPort | null;
  /** The card has submitted (or left confirm); late results must not repaint. */
  submitted: boolean;
}): LinkPreviewState {
  const [state, setState] = useState<CloudLinkPreview>(EMPTY);
  const requested = useRef<Set<string>>(new Set());
  const submittedRef = useRef(submitted);
  const latestGrant = useRef(grantId);
  const activeGrant = useRef(grantId);
  const alive = useRef(true);
  submittedRef.current = submitted;
  latestGrant.current = grantId;

  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
    };
  }, []);

  // PV-CR-1: a new grant never inherits the previous link's preview or CLD-09
  // verdict; the reset runs before the fetch effect below.
  useEffect(() => {
    if (activeGrant.current === grantId) return;
    activeGrant.current = grantId;
    requested.current = new Set();
    setState(EMPTY);
  }, [grantId]);

  useEffect(() => {
    if (!port?.linkPreview || requested.current.has(grantId)) return;
    requested.current.add(grantId);
    const apply = (result: CloudLinkPreview) => {
      if (!alive.current || submittedRef.current || latestGrant.current !== grantId) return;
      setState(result);
    };
    void port.linkPreview({ expectedSessionId: sessionId, grantId }).then(
      apply,
      () => {
        // CLD-PV-2: failures stay silent; the plain card remains.
        apply({ preview: null, resourceStatus: "unknown" });
      },
    );
  }, [grantId, sessionId, port]);

  return { preview: state.preview, resourceStatus: state.resourceStatus };
}
