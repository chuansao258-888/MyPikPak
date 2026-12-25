import type { KeyboardEvent } from "react";
import { heldPress } from "./shortcuts/keyPress";

/**
 * KBD-2, KBD-3: Enter only ever means yes. The confirming button of a dialog carries
 * `data-dialog-confirm`; a dialog without one has nothing to confirm.
 *
 * A field that names its own Enter with `enterKeyHint` (search, add) keeps it: it is not the field
 * the dialog wants filled in, and Enter there never confirms the dialog.
 *
 * LC-64: a check box or a radio button has no Enter of its own, so Enter there confirms too.
 */
const CONFIRM_SELECTOR = "[data-dialog-confirm]";
const DECLINE_SELECTOR = ".mp-detail-close, [data-dialog-cancel], .mp-dialog-footer button";
const FIELD_SELECTOR = "input, textarea";
const ONE_LINE_TYPES = new Set(["text", "password", "email", "number", "tel", "url"]);
const CHOICE_TYPES = new Set(["checkbox", "radio"]);

const isMultiLine = (target: EventTarget | null) => target instanceof HTMLTextAreaElement;

const ownsEnter = (field: HTMLInputElement | HTMLTextAreaElement) => field.hasAttribute("enterkeyhint");

const isOneLineField = (target: EventTarget | null): target is HTMLInputElement =>
  target instanceof HTMLInputElement && ONE_LINE_TYPES.has(target.type) && !ownsEnter(target);

const isChoice = (target: EventTarget | null) =>
  (target instanceof HTMLInputElement && CHOICE_TYPES.has(target.type))
    || (target instanceof HTMLElement && target.matches('[role="checkbox"], [role="radio"]'));

function isFieldToFill(element: Element): element is HTMLInputElement | HTMLTextAreaElement {
  return (isOneLineField(element) || (element instanceof HTMLTextAreaElement && !ownsEnter(element)))
    && !element.matches(":disabled") && !element.readOnly;
}

export function confirmButton(panel: HTMLElement): HTMLButtonElement | null {
  return panel.querySelector<HTMLButtonElement>(`${CONFIRM_SELECTOR}:not(:disabled):not([aria-disabled="true"])`);
}

export interface FirstFocus {
  target: HTMLElement;
  /** The confirming button is still disabled; it takes the focus from the panel once it can run. */
  awaitsConfirm: boolean;
}

/** The field to fill in, else the confirming button; never ✕ and never 取消. */
// reuse-ignore: the focus rule Dialog itself calls (KBD-2), split out of that component
export function firstDialogFocus(panel: HTMLElement, focusable: string, isHidden: (element: HTMLElement) => boolean): FirstFocus {
  if (!panel.querySelector(CONFIRM_SELECTOR)) {
    const first = [...panel.querySelectorAll<HTMLElement>(focusable)].find((element) => !element.matches(DECLINE_SELECTOR) && !isHidden(element));
    return { target: first ?? panel, awaitsConfirm: false };
  }
  // `autoFocus` has already chosen among several fields.
  const current = document.activeElement;
  if (current instanceof HTMLElement && panel.contains(current) && isFieldToFill(current)) return { target: current, awaitsConfirm: false };
  const field = [...panel.querySelectorAll<HTMLElement>(FIELD_SELECTOR)].find((element) => isFieldToFill(element) && !isHidden(element));
  if (field) return { target: field, awaitsConfirm: false };
  const confirm = confirmButton(panel);
  return { target: confirm ?? panel, awaitsConfirm: !confirm };
}

function consume(event: KeyboardEvent): void {
  event.preventDefault();
  event.stopPropagation();
}

const belongsToPanel = (event: KeyboardEvent, panel: HTMLElement) =>
  event.target instanceof Node && panel.contains(event.target) && !event.nativeEvent.isComposing;

/** Before any control of the dialog sees the key: a held key and a closing dialog run nothing,
 *  Ctrl+Enter confirms from everywhere. */
export function handleDialogKeyCapture(
  event: KeyboardEvent, panel: HTMLElement, openingPress: Readonly<Record<string, number | null>>, closing: boolean,
  ignoreChoiceEnter: boolean,
): void {
  if ((event.key !== "Enter" && event.key !== " ") || !belongsToPanel(event, panel)) return;
  const press = heldPress(event.key);
  const opening = press !== null && press === openingPress[event.key];
  const typing = isMultiLine(event.target) || (event.key === " " && event.target instanceof HTMLInputElement);
  const confirmShortcut = event.key === "Enter" && (event.ctrlKey || event.metaKey) && !event.altKey;
  if (closing || opening || (event.repeat && !typing) || (ignoreChoiceEnter && !confirmShortcut && event.key === "Enter" && isChoice(event.target))) {
    consume(event);
    return;
  }
  if (confirmShortcut) {
    consume(event);
    confirmButton(panel)?.click();
  }
}

/** After the control with the focus: Enter on the panel, in a one-line field or on a choice confirms, or does nothing. */
export function handleDialogEnter(event: KeyboardEvent, panel: HTMLElement): void {
  if (event.defaultPrevented || event.shiftKey || event.altKey || !belongsToPanel(event, panel)) return;
  if (event.target !== panel && !isOneLineField(event.target) && !(event.target instanceof HTMLInputElement && isChoice(event.target))) return;
  consume(event);
  confirmButton(panel)?.click();
}

export const openingPresses = (): Readonly<Record<string, number | null>> => ({ Enter: heldPress("Enter"), " ": heldPress(" ") });
