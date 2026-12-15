import { useLayoutEffect, useRef, useState, type RefObject } from "react";

/** LIB-R1-1: the tallest card in the first rendered row (border-box). The
 *  virtualiser adds the CSS row gap to this to form the stride, so this is the
 *  card height, not the pitch. Row membership is the first card's `top`. */
export function firstRowMaxHeight(cards: ReadonlyArray<{ top: number; height: number }>): number {
  if (cards.length === 0) return 0;
  const firstTop = cards[0]!.top;
  let max = 0;
  for (const card of cards) {
    if (card.top !== firstTop) break;
    if (card.height > max) max = card.height;
  }
  return max;
}

/** LIB-R1-1: a sub-pixel move must not update the stride, or the total height
 *  flips between near-equal values while a wheel scroll renders mixed rows. */
export function rowPitchChanged(previous: number, next: number): boolean {
  return Math.abs(next - previous) >= 1;
}

interface Options {
  listRef: RefObject<HTMLElement | null>;
  cardSelector: string;
  /** Height used until the first measurement (matches the grid's old default). */
  initial: number;
}

/** Measures a virtualised grid's row height once per layout, never per scroll
 *  frame: on mount, when the list resizes (data arrival, column count change)
 *  and when the caller's `initial` fallback changes. All three artwork grids
 *  share this so a wall of mixed-height cards keeps one stride (LIB-R1-1). */
export function useRowPitch({ listRef, cardSelector, initial }: Options): number {
  const [height, setHeight] = useState(initial);
  const lastRef = useRef(initial);
  useLayoutEffect(() => {
    const list = listRef.current;
    if (!list) return;
    const measure = () => {
      const cards = Array.from(list.querySelectorAll<HTMLElement>(cardSelector)).map((card) => ({
        top: card.offsetTop,
        height: card.getBoundingClientRect().height,
      }));
      const next = firstRowMaxHeight(cards);
      if (next <= 0 || !rowPitchChanged(lastRef.current, next)) return;
      // Keep the fractional height: the spacer padding must match the rendered
      // card exactly, or overscan rows drift the total by a fraction of a pixel
      // and the scrollbar thumb still jumps between near-equal heights.
      lastRef.current = next;
      setHeight(next);
    };
    measure();
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(measure);
    observer.observe(list);
    return () => observer.disconnect();
  }, [listRef, cardSelector, initial]);
  return height;
}
