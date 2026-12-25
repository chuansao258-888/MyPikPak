/** RCM-1/KBD-1: what counts as the panel of a page, and who keeps the right click or the key instead. */

/** Everything between the sidebar and the right edge, the toolbar height included. */
const PANEL_SELECTOR = ".mp-main-col";

/** Shows itself only in the gap between the sidebar and the panel, which belongs to the page too. */
const LAYOUT_SELECTOR = ".mp-shell-layout";

/** Layers that answer a right click themselves (the exceptions of RCM-1). */
const OWN_LAYER_SELECTOR = [
  '[role="menu"]',
  '[role="dialog"]',
  '[role="alertdialog"]',
  "dialog",
  ".mp-dialog-mask",
  ".mp-select-list",
  ".mp-toast",
  ".mp-batch-result",
  ".mp-bubble-anchor",
  ".mp-selection-bar",
].join(", ");

/** KBD-1: while one of these is open the keys belong to it, not to the page behind it. */
const OPEN_LAYER_SELECTOR = '[role="menu"], dialog[open], [role="dialog"], [role="alertdialog"], .mp-viewer-root, .mp-scrape-panel';

/** A kept page that is not on screen; a layer left open in it takes no keys. */
const HIDDEN_PAGE_SELECTOR = '[inert], [aria-hidden="true"]';

const TOGGLE_INPUT_TYPES = new Set(["button", "checkbox", "color", "file", "image", "radio", "range", "reset", "submit"]);

/** A place where typing makes text: there the keys and the menu of the web view keep their meaning. */
export function isTextField(target: EventTarget | null): boolean {
  if (!(target instanceof Element)) return false;
  const field = target.closest<HTMLElement>("input, textarea, [contenteditable]:not([contenteditable='false'])");
  if (!field) return false;
  return !(field instanceof HTMLInputElement && TOGGLE_INPUT_TYPES.has(field.type));
}

export function isLayerOpen(): boolean {
  return [...document.querySelectorAll(OPEN_LAYER_SELECTOR)].some((layer) => !layer.closest(HIDDEN_PAGE_SELECTOR));
}

/** True when the point belongs to the page itself: inside its panel and on no layer of its own. */
export function isPagePoint(page: HTMLElement, target: EventTarget | null): boolean {
  if (!(target instanceof Element)) return false;
  const panel = page.closest<HTMLElement>(PANEL_SELECTOR) ?? page;
  return (panel.contains(target) || target.matches(LAYOUT_SELECTOR)) && !target.closest(OWN_LAYER_SELECTOR) && !isTextField(target);
}
