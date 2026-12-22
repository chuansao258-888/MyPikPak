/** Watches the list tail inside `.mp-content-scroll` and requests the next page near the bottom. */
export function watchLoadMoreSentinel(
  page: HTMLElement | null,
  tail: HTMLElement | null,
  onLoadMore: () => void,
): (() => void) | null {
  const scroll = page?.closest<HTMLElement>(".mp-content-scroll");
  if (!scroll || !tail) {
    return null;
  }
  const check = () => {
    if (
      scroll.clientHeight > 0 &&
      tail.getBoundingClientRect().top - scroll.getBoundingClientRect().bottom <= scroll.clientHeight
    ) {
      onLoadMore();
    }
  };
  check();
  scroll.addEventListener("scroll", check, { passive: true });
  const resize = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(check);
  resize?.observe(scroll);
  if (page) {
    resize?.observe(page);
  }
  return () => {
    scroll.removeEventListener("scroll", check);
    resize?.disconnect();
  };
}
