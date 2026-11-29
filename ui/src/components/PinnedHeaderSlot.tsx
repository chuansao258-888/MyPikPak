import {
  createContext,
  useCallback,
  useContext,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { createPortal } from "react-dom";

/**
 * UI-R62 A8: a page that pins its title row renders the row into a fixed slot that AppShell owns,
 * above `.mp-content-scroll`. The row never scrolls, so the list is clipped at its lower edge and
 * no blur, fade or glass band is needed between the toolbar and the list.
 */
export interface PinnedHeaderSlotValue {
  /** The slot element AppShell renders; null before its first commit. */
  host: HTMLElement | null;
  claim: () => void;
  release: () => void;
}

const PinnedHeaderContext = createContext<PinnedHeaderSlotValue | null>(null);

/** Anchor element → the title row its page hoisted, so page code can still find its own heading. */
const hoistedRows = new WeakMap<HTMLElement, HTMLElement>();

export function PinnedHeaderSlotProvider({ value, children }: { value: PinnedHeaderSlotValue; children: ReactNode }) {
  return <PinnedHeaderContext.Provider value={value}>{children}</PinnedHeaderContext.Provider>;
}

/** AppShell-side half: the slot element plus the refcount telling the shell a row is pinned. */
export function usePinnedHeaderController() {
  const [host, setHost] = useState<HTMLDivElement | null>(null);
  const [pinned, setPinned] = useState(false);
  const owners = useRef(0);
  const claim = useCallback(() => {
    owners.current += 1;
    setPinned(true);
  }, []);
  const release = useCallback(() => {
    owners.current = Math.max(0, owners.current - 1);
    setPinned(owners.current > 0);
  }, []);
  const value = useMemo<PinnedHeaderSlotValue>(() => ({ host, claim, release }), [host, claim, release]);
  return { value, setHost, pinned };
}

// jsdom lays nothing out, so an unmeasurable page keeps its row where it renders.
const measurable = typeof ResizeObserver !== "undefined";

/**
 * Renders a page's pinned title row in the shell slot while that page is on screen, and not at all
 * while it is hidden: a keep-alive page is hidden with `display: none`, and putting its row back in
 * the page's flow there would push the list down by the row's height and skew the scroll offset the
 * page restores with (SRC-B05, BRW-B15). With no shell slot at all (a page rendered outside
 * AppShell) the row keeps its place in the flow.
 */
export function PinnedHeader({ children }: { children: ReactNode }) {
  const ctx = useContext(PinnedHeaderContext);
  const anchorRef = useRef<HTMLDivElement>(null);
  const rowRef = useRef<HTMLDivElement>(null);
  const [onScreen, setOnScreen] = useState(!measurable);
  const host = ctx?.host ?? null;

  // Changes the page does not re-render for (a viewport resize, a keep-alive wrapper toggling).
  useLayoutEffect(() => {
    const anchor = anchorRef.current;
    if (!anchor || !measurable) return;
    const observer = new ResizeObserver(() => setOnScreen(anchor.getBoundingClientRect().width > 0));
    observer.observe(anchor);
    return () => observer.disconnect();
  }, []);

  // And on every commit: when the app hides this page in the same commit that shows another pinned
  // page, an observer-only check would let the old row stay in the slot for a frame and paint two
  // title rows at once. Layout effects run before paint, so this hands the slot over in place.
  useLayoutEffect(() => {
    const anchor = anchorRef.current;
    if (anchor && measurable) setOnScreen(anchor.getBoundingClientRect().width > 0);
  });

  const hoisted = onScreen && host !== null;

  useLayoutEffect(() => {
    if (!ctx || !hoisted) return;
    ctx.claim();
    return () => ctx.release();
  }, [ctx, hoisted]);

  useLayoutEffect(() => {
    const anchor = anchorRef.current;
    const row = rowRef.current;
    if (!anchor || !row) return;
    hoistedRows.set(anchor, row);
    return () => {
      hoistedRows.delete(anchor);
    };
  });

  const row = (
    <div ref={rowRef} className="mp-content-title-row mp-content-title-row--pinned" data-testid="pinned-title-row">
      {children}
    </div>
  );

  return (
    <>
      <div ref={anchorRef} className="mp-pinned-header-anchor" data-mp-pinned-anchor="" aria-hidden="true" />
      {host ? (hoisted ? createPortal(row, host) : null) : <div className="mp-pinned-header-local">{row}</div>}
    </>
  );
}

/**
 * The page's own heading, whether its pinned title row is hoisted into the shell slot or still in
 * the page's flow: `root.querySelector("h1")` alone would miss a hoisted row.
 */
export function queryPageHeading(root: HTMLElement | null): HTMLElement | null {
  if (!root) return null;
  const inFlow = root.querySelector<HTMLElement>("h1");
  if (inFlow) return inFlow;
  const anchor = root.querySelector<HTMLElement>("[data-mp-pinned-anchor]");
  if (!anchor) return null;
  return hoistedRows.get(anchor)?.querySelector<HTMLElement>("h1") ?? null;
}
