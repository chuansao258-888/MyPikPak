import { useEffect, useLayoutEffect, useRef, type RefObject } from "react";
import type { CollectionViewMode } from "../../../components";
import {
  DURATION,
  EASE,
  runInterruptibleAnimation,
  VIEW_SWITCH_KEYFRAMES,
  VIEW_SWITCH_OPTIONS,
  VIEW_SWITCH_REDUCED_KEYFRAMES,
} from "../../../components/motion";
import type { DriveEntry } from "../../../domain/drive";

interface Options {
  contentRef: RefObject<HTMLElement | null>;
  routeKey: string;
  navDepth: number;
  view: CollectionViewMode;
  activeId: string | null;
  workFolder: DriveEntry | null;
  routeFolder: DriveEntry | null;
}

// reuse-ignore: moved page motion on the shared runInterruptibleAnimation; useNavIndicator animates the sidebar marker
export function useCollectionMotion({ contentRef, routeKey, navDepth, view, activeId, workFolder, routeFolder }: Options) {
  const viewAnimRef = useRef<Animation | null>(null);
  const navAnimRef = useRef<Animation | null>(null);
  const prevViewRef = useRef(view);
  const prevCollectionIdRef = useRef(activeId);
  const prevRouteKeyRef = useRef(routeKey);
  const prevNavDepthRef = useRef(navDepth);
  useLayoutEffect(() => {
    const previousRouteKey = prevRouteKeyRef.current;
    const previousDepth = prevNavDepthRef.current;
    prevRouteKeyRef.current = routeKey;
    prevNavDepthRef.current = navDepth;
    if (previousRouteKey === routeKey) return;
    const direction = navDepth < previousDepth ? "back" : "forward";
    runInterruptibleAnimation(
      contentRef.current,
      navAnimRef,
      [{ opacity: 0, transform: `translateX(${direction === "back" ? -8 : 8}px)` }, { opacity: 1, transform: "translateX(0)" }],
      [{ opacity: 0 }, { opacity: 1 }],
      { duration: DURATION.fast, easing: EASE.standard },
    );
  }, [routeKey, navDepth]);
  useLayoutEffect(() => {
    const previousView = prevViewRef.current;
    const previousCollectionId = prevCollectionIdRef.current;
    prevViewRef.current = view;
    prevCollectionIdRef.current = activeId;
    if (previousView === view) return;
    // UI-R68c: switching collections is horizontal navigation; a remembered
    // view difference must not stack the vertical view-switch motion on it.
    if (previousCollectionId !== activeId) return;
    // UI-R68b: only an active collection's poster/list swap animates; work,
    // folder routes, overview and the empty state have no grid↔list pair.
    if (workFolder || routeFolder || !activeId) return;
    const target = contentRef.current?.querySelector<HTMLElement>(".mp-work-poster-scroll, .mp-list-panel") ?? null;
    runInterruptibleAnimation(
      target,
      viewAnimRef,
      VIEW_SWITCH_KEYFRAMES,
      VIEW_SWITCH_REDUCED_KEYFRAMES,
      VIEW_SWITCH_OPTIONS,
    );
  }, [view, workFolder, routeFolder, activeId]);
  useEffect(() => () => {
    viewAnimRef.current?.cancel();
    navAnimRef.current?.cancel();
  }, []);
}
