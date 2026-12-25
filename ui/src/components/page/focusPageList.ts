const ROW_SELECTOR = [
  '[role="listbox"] [role="option"][tabindex]',
  "[data-entry-id][tabindex]",
  "[data-work-id][tabindex]",
  "tbody tr[tabindex]",
].join(", ");

const isOnScreen = (row: HTMLElement) => {
  const rect = row.getBoundingClientRect();
  return rect.height > 0 && rect.bottom > 0 && rect.top < window.innerHeight;
};

/**
 * KBD-1: after Ctrl+A the focus is on the list, so the arrow keys go on from there. A focus that is
 * already on a row stays; otherwise the Tab stop of the list takes it (UI-36), or the first row on
 * screen when the Tab stop is scrolled away.
 */
export function focusPageList(page: HTMLElement): void {
  const rows = [...page.querySelectorAll<HTMLElement>(ROW_SELECTOR)].filter((row) => !row.closest('[aria-hidden="true"], [inert]'));
  const active = document.activeElement;
  if (rows.length === 0 || rows.some((row) => row === active)) return;
  const stop = rows.find((row) => row.tabIndex === 0);
  const target = stop && isOnScreen(stop) ? stop : rows.find(isOnScreen) ?? stop ?? rows[0];
  target?.focus({ preventScroll: true });
}
