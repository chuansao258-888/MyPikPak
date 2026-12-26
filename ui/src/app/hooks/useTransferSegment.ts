import { useCallback, useEffect, useMemo, useRef, useState, type Dispatch, type SetStateAction } from "react";
import { queryPageHeading } from "../../components";
import type { CloudTaskFilter } from "../../features/cloud-downloads";
import { queryPressedSegment, type TransferFilter, type TransferSegment } from "../../features/transfers";
import type { AppRoute } from "../routes";

export type { TransferSegment } from "../../features/transfers";
export type TransferSegmentControl = ReturnType<typeof useTransferSegment>;

/** The filters a segment can open with; `scrape` gets its own type with its page. */
export interface SegmentFilters {
  download: TransferFilter;
  upload: TransferFilter;
  cloud: CloudTaskFilter;
  scrape: string;
}

/** SCT-1: opens 传输 at a segment. Without one, or with one this account cannot use, it shows the last. */
export type OpenSegment = <S extends TransferSegment>(segment?: S, filter?: SegmentFilters[S]) => void;

/** The page 刮削 turns this on. */
const SCRAPE_SEGMENT_READY: boolean = false;

interface SegmentState {
  chosen: TransferSegment;
  filters: Partial<SegmentFilters>;
  /** Every way in but the control mounts the page anew. */
  epoch: number;
}

const INITIAL: SegmentState = { chosen: "download", filters: {}, epoch: 0 };

/** SCT-1, SCT-2, SCT-9: the one state of what 传输 shows, with the filter each segment was left with. */
export function useTransferSegment({
  sessionId, activePage, setActivePage, hasTransfers, canUpload, hasCloud, hasLibrary,
}: {
  sessionId: string | undefined;
  activePage: AppRoute;
  setActivePage: Dispatch<SetStateAction<AppRoute>>;
  hasTransfers: boolean;
  canUpload: boolean;
  hasCloud: boolean;
  hasLibrary: boolean;
}) {
  const [state, setState] = useState(INITIAL);
  const focusOn = useRef<"title" | "control">("title");

  const available = useMemo<readonly TransferSegment[]>(() => {
    const usable: Record<TransferSegment, boolean> = {
      download: hasTransfers, upload: canUpload, cloud: hasCloud, scrape: SCRAPE_SEGMENT_READY && hasLibrary,
    };
    return (["download", "upload", "cloud", "scrape"] as const).filter((segment) => usable[segment]);
  }, [hasTransfers, canUpload, hasCloud, hasLibrary]);
  const segment = available.includes(state.chosen) ? state.chosen : available[0] ?? "download";

  useEffect(() => { focusOn.current = "title"; setState(INITIAL); }, [sessionId]);
  useEffect(() => { if (activePage !== "transfers") focusOn.current = "title"; }, [activePage]);

  /** Chooses a segment for the next look at 传输 and stays on the current page. */
  const showSegment = useCallback(<S extends TransferSegment>(next: S, filter?: SegmentFilters[S]) => {
    if (!available.includes(next)) return;
    focusOn.current = "title";
    setState((prev) => ({
      chosen: next,
      filters: filter === undefined ? prev.filters : { ...prev.filters, [next]: filter },
      epoch: prev.epoch + 1,
    }));
  }, [available]);

  const openSegment = useCallback<OpenSegment>((next, filter) => {
    if (available.length === 0) return;
    if (next) showSegment(next, filter);
    setActivePage("transfers");
  }, [available, setActivePage, showSegment]);

  /** A change with the control itself. */
  const changeSegment = useCallback((next: TransferSegment) => {
    if (next === segment) return;
    focusOn.current = "control";
    setState((prev) => ({ ...prev, chosen: next }));
  }, [segment]);

  const keepFilter = useCallback(<S extends TransferSegment>(of: S, filter: SegmentFilters[S]) => {
    setState((prev) => prev.filters[of] === filter ? prev : { ...prev, filters: { ...prev.filters, [of]: filter } });
  }, []);

  /** SCT-9: the control keeps the focus after a change with it, else the title gets it. */
  const onPageReady = useCallback((page: HTMLElement | null) => {
    const target = focusOn.current === "control" ? queryPressedSegment(page) : null;
    (target ?? queryPageHeading(page))?.focus({ preventScroll: true });
  }, []);

  const { filters, epoch } = state;
  return useMemo(() => ({
    segment, available, filters, epoch, showSegment, openSegment, changeSegment, keepFilter, onPageReady,
  }), [segment, available, filters, epoch, showSegment, openSegment, changeSegment, keepFilter, onPageReady]);
}
