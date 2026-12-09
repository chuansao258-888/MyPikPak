import { isReducedMotionActive, SPRING_SNAPPY_EASING } from "../../../components/motion";

/**
 * BRW-B18c: the entrance and the neighbour FLIP share one duration (240 ms, ≤3% overshoot); the
 * selection tint runs longer but is driven by React (`data-restoring`) so it survives a row being
 * remounted by virtualisation. This module only runs the transient Web Animations.
 */
export const RESTORE_ENTRANCE_MS = 240;
export const RESTORE_REDUCED_MS = 120;
/** How long `data-restoring` (and its tint) is held before React clears it. */
export const RESTORE_FLAG_MS = 1200;

const SCROLL_SELECTOR = ".mp-content-scroll";

interface Cell { id: string; el: HTMLElement; top: number; contentTop: number }

function readCells(container: HTMLElement): Cell[] {
  // BRW-B18-R7: positions are content-relative (viewport top + scrollTop), so a FLIP delta
  // stays correct even if the user scrolls between the snapshot and the playback.
  const scroll = container.closest<HTMLElement>(SCROLL_SELECTOR) ?? container;
  const scrollTop = scroll.scrollTop;
  return Array.from(container.querySelectorAll<HTMLElement>("[data-entry-id]"))
    .map((el) => {
      const top = el.getBoundingClientRect().top;
      return { id: el.dataset.entryId!, el, top, contentTop: top + scrollTop };
    });
}

function isInViewport(container: HTMLElement, top: number): boolean {
  const scroll = container.closest<HTMLElement>(SCROLL_SELECTOR) ?? container;
  const bounds = scroll.getBoundingClientRect();
  return top >= bounds.top - 8 && top <= bounds.bottom + 8;
}

function animate(el: HTMLElement, keyframes: Keyframe[], options: KeyframeAnimationOptions): void {
  if (typeof el.animate !== "function") return;
  el.animate(keyframes, { fill: "none", ...options }).finished?.catch(() => undefined);
}

/**
 * Plays the entrance over the re-inserted rows and the FLIP over the visible neighbours they
 * pushed aside. `snapshot` holds each still-present row's content-relative top (see
 * measureRestoreSnapshot) *before* the insertion, so a neighbour FLIPs from its old slot into
 * the new one instead of jumping, even if the view scrolled in between.
 */
export function playRestoreMotion(
  container: HTMLElement,
  restoredIds: readonly string[],
  snapshot: ReadonlyMap<string, number>,
): void {
  const restored = new Set(restoredIds);
  const cells = readCells(container);
  const grid = Boolean(container.querySelector(".mp-file-grid")) || cells.some(({ el }) => el.classList.contains("mp-file-card"));
  const reduced = isReducedMotionActive();

  for (const { id, el, top, contentTop } of cells) {
    if (restored.has(id)) {
      if (reduced) {
        animate(el, [{ opacity: 0 }, { opacity: 1 }], { duration: RESTORE_REDUCED_MS, easing: "ease-out" });
      } else if (grid) {
        animate(el, [{ opacity: 0, transform: "scale(0.96)" }, { opacity: 1, transform: "scale(1)" }], {
          duration: RESTORE_ENTRANCE_MS, easing: SPRING_SNAPPY_EASING,
        });
      } else {
        animate(el, [{ opacity: 0, transform: "translateY(-4px)" }, { opacity: 1, transform: "translateY(0)" }], {
          duration: RESTORE_ENTRANCE_MS, easing: SPRING_SNAPPY_EASING,
        });
      }
      continue;
    }
    if (reduced) continue;
    const old = snapshot.get(id);
    if (old === undefined) continue;
    const delta = old - contentTop;
    if (Math.abs(delta) < 1 || !isInViewport(container, top)) continue;
    animate(el, [{ transform: `translateY(${delta}px)` }, { transform: "translateY(0)" }], {
      duration: RESTORE_ENTRANCE_MS, easing: SPRING_SNAPPY_EASING,
    });
  }
}

/** Snapshot every row's content-relative position so a later insertion can FLIP the neighbours
 *  it displaces even after the container scrolled (BRW-B18-R7). */
export function measureRestoreSnapshot(container: HTMLElement): Map<string, number> {
  const map = new Map<string, number>();
  for (const { id, contentTop } of readCells(container)) map.set(id, contentTop);
  return map;
}
