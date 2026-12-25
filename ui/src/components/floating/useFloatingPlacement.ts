import { useCallback, useLayoutEffect, useMemo, useRef, useState, type CSSProperties, type RefObject } from "react";
import {
  computeFloatingGeometry,
  type FloatingAlign,
  type FloatingAnchor,
  type FloatingGeometry,
  type FloatingPlacement,
  type FloatingPoint,
  type FloatingRect,
  type FloatingSide,
} from "./geometry";

export interface UseFloatingPlacementOptions {
  /** Element anchor; may be a virtual anchor (see `spanAnchor`). */
  anchor?: HTMLElement | FloatingAnchor | null;
  /** Viewport-space point anchor for context menus (offset is not applied). */
  point?: FloatingPoint | null;
  /** The floating element to measure and observe. */
  floatingRef: RefObject<HTMLElement | null>;
  placement?: FloatingPlacement;
  /** Gap between an element anchor and the floating layer. */
  offset?: number;
  /** Minimum distance to the viewport edge. */
  margin?: number;
  /** Sets the floating layer's min-width (and horizontal clamp extent) to the anchor width. */
  matchWidth?: boolean;
  /** "fixed" positions in viewport coordinates; "absolute" positions relative to `container` (or the document). */
  strategy?: "fixed" | "absolute";
  /** Positioned ancestor that supplies the coordinate origin for `strategy: "absolute"`. */
  container?: HTMLElement | null;
  /** Overrides the flip threshold on the preferred side (e.g. Select's 160 px minimum). */
  minSpace?: number;
  /** Whether the floating layer is mounted; defaults to true. State is kept while false for exit animations. */
  open?: boolean;
}

export interface FloatingPlacementResult {
  style: CSSProperties;
  measure: () => void;
  measured: boolean;
  side: FloatingSide | null;
  align: FloatingAlign;
  availableSpace: number;
  resolvedPlacement: FloatingPlacement;
}

interface MeasuredState {
  geometry: FloatingGeometry;
  placement: FloatingPlacement;
}

function sameGeometry(a: FloatingGeometry | null, b: FloatingGeometry): boolean {
  if (!a) return false;
  return a.left === b.left
    && a.top === b.top
    && a.viewportLeft === b.viewportLeft
    && a.viewportTop === b.viewportTop
    && a.side === b.side
    && a.align === b.align
    && a.transformOrigin === b.transformOrigin
    && a.availableSpace === b.availableSpace
    && a.minWidth === b.minWidth;
}

function viewportBounds(): FloatingRect {
  const width = typeof window !== "undefined" ? window.innerWidth : 0;
  const height = typeof window !== "undefined"
    ? (window.innerHeight || document.documentElement?.clientHeight || 0)
    : 0;
  return { left: 0, top: 0, right: width, bottom: height, width, height };
}

function isElementAnchor(anchor: HTMLElement | FloatingAnchor | null | undefined): anchor is HTMLElement {
  return Boolean(anchor) && typeof (anchor as Element).getBoundingClientRect === "function"
    && "nodeType" in (anchor as object);
}

/**
 * Shared placement for floating layers (R18): measures at most twice per open
 * (anchor + floating), flips the side when the preferred side does not fit,
 * clamps to the viewport, and tracks size changes with a ResizeObserver.
 */
// reuse-ignore: UIF R18 entry point (UIF-05); replaces the 24 hand-placed menus in Phase 2
export function useFloatingPlacement(options: UseFloatingPlacementOptions): FloatingPlacementResult {
  const {
    anchor = null,
    point = null,
    floatingRef,
    placement = "bottom-start",
    offset = 6,
    margin = 8,
    matchWidth = false,
    strategy = "fixed",
    container = null,
    minSpace,
    open = true,
  } = options;
  const latest = useRef(options);
  latest.current = options;
  const [state, setState] = useState<MeasuredState | null>(null);

  const compute = useCallback(() => {
    const current = latest.current;
    const floating = current.floatingRef.current;
    const anchorTarget = current.anchor ?? null;
    const pointTarget = current.point ?? null;
    if (!floating || (!anchorTarget && !pointTarget)) {
      setState((previous) => (previous === null ? previous : null));
      return;
    }
    const anchorRect: FloatingRect = pointTarget
      ? { left: pointTarget.x, top: pointTarget.y, right: pointTarget.x, bottom: pointTarget.y, width: 0, height: 0 }
      : anchorTarget!.getBoundingClientRect();
    const floatingRect = floating.getBoundingClientRect();
    const bounds = viewportBounds();
    const currentStrategy = current.strategy ?? "fixed";
    const currentContainer = current.container ?? null;
    let originLeft = 0;
    let originTop = 0;
    let originBottom = bounds.bottom;
    if (currentStrategy === "absolute") {
      if (currentContainer) {
        const containerRect = currentContainer.getBoundingClientRect();
        originLeft = containerRect.left;
        originTop = containerRect.top;
        originBottom = containerRect.bottom;
      } else {
        originLeft = -(window.scrollX || 0);
        originTop = -(window.scrollY || 0);
        originBottom = bounds.bottom + (window.scrollY || 0);
      }
    }
    const geometry = computeFloatingGeometry({
      anchorRect,
      floatingSize: { width: floatingRect.width, height: floatingRect.height },
      placement: current.placement ?? "bottom-start",
      offset: pointTarget ? 0 : (current.offset ?? 6),
      margin: current.margin ?? 8,
      matchWidth: pointTarget ? false : (current.matchWidth ?? false),
      minSpace: current.minSpace,
      bounds,
      origin: { left: originLeft, top: originTop, bottom: originBottom },
    });
    const resolvedPlacement = `${geometry.side}-${geometry.align}` as FloatingPlacement;
    setState((previous) => (
      previous && previous.placement === resolvedPlacement && sameGeometry(previous.geometry, geometry)
        ? previous
        : { geometry, placement: resolvedPlacement }
    ));
  }, []);

  const hasAnchor = Boolean(anchor || point);
  const pointX = point?.x;
  const pointY = point?.y;

  useLayoutEffect(() => {
    if (!hasAnchor) {
      setState(null);
      return undefined;
    }
    if (!open) return undefined;
    const floating = floatingRef.current;
    if (!floating) return undefined;
    compute();

    let primed = false;
    const observer = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(() => {
      // Browsers deliver one initial notification right after observe(); skip it
      // so opening measures at most twice (anchor + floating).
      if (!primed) {
        primed = true;
        return;
      }
      compute();
    });
    observer?.observe(floating);
    const anchorElement = point ? null : anchor;
    if (isElementAnchor(anchorElement)) observer?.observe(anchorElement);

    const handleResize = () => compute();
    window.addEventListener("resize", handleResize);
    return () => {
      observer?.disconnect();
      window.removeEventListener("resize", handleResize);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open, hasAnchor, anchor, pointX, pointY, placement, offset, margin, matchWidth, strategy, container, minSpace, compute]);

  const measure = useCallback(() => compute(), [compute]);

  const geometry = state?.geometry ?? null;
  const style = useMemo<CSSProperties>(() => {
    if (!geometry) return { position: strategy };
    // LC-43: always pin to the clamped top edge. A bottom offset on a top-side
    // placement ignored the edge shift and pushed tall menus out of the window.
    const next: CSSProperties = {
      position: strategy,
      left: geometry.left,
      top: geometry.top,
      transformOrigin: geometry.transformOrigin,
    };
    if (geometry.minWidth !== undefined) next.minWidth = geometry.minWidth;
    return next;
  }, [geometry, strategy]);

  return {
    style,
    measure,
    measured: state !== null,
    side: geometry?.side ?? null,
    align: geometry?.align ?? "start",
    availableSpace: geometry?.availableSpace ?? 0,
    resolvedPlacement: state?.placement ?? placement,
  };
}
