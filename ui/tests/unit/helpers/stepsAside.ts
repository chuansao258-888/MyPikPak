import { waitFor } from "@testing-library/react";
import { expect } from "vitest";

export interface StepsAsideOptions {
  /** Press the confirming button synchronously on the currently open dialog or panel. */
  confirm: () => void;
  /** Optional accessible name of the dialog that must close when another dialog stays open on purpose. */
  dialogName?: string | RegExp;
  /** Extra assertions run immediately after the built-in checks (before the port answers). */
  expectSteppedAside?: () => void;
  /** Resolve/reject the pending port call with a failure so rollback can be checked. */
  fail: () => void | Promise<void>;
  /** Assert the failure state (surface back with values, or error notice/rollback). */
  expectAfterFailure: () => void | Promise<void>;
  /** Root element to check for open dialogs or locked controls (defaults to document.body). */
  root?: ParentNode;
}

function dialogAccessibleName(el: Element): string {
  const ariaLabel = el.getAttribute("aria-label");
  if (ariaLabel) return ariaLabel;
  const labelledBy = el.getAttribute("aria-labelledby");
  if (labelledBy) {
    const owner = el.ownerDocument ?? document;
    const text = labelledBy
      .split(/\s+/)
      .map((id) => owner.getElementById(id)?.textContent?.trim() ?? "")
      .filter(Boolean)
      .join(" ");
    if (text) return text;
  }
  return "";
}

function matchesDialogName(el: Element, dialogName: string | RegExp): boolean {
  const name = dialogAccessibleName(el);
  return typeof dialogName === "string" ? name === dialogName : dialogName.test(name);
}

/**
 * UX-01 / LC-126 G3 runtime proof helper:
 * presses the confirm action synchronously while the backend port never answers,
 * verifies in the same turn that no dialog stays open (or the named dialog closed)
 * and no button/fieldset is left locked (`pending`/spinner or `aria-busy`), runs
 * any extra `expectSteppedAside` checks, then triggers failure and verifies the
 * caller's rollback / restored surface assertion.
 */
export async function expectStepsAside(options: StepsAsideOptions): Promise<void> {
  const root = options.root ?? document.body;
  options.confirm();

  if (options.dialogName !== undefined) {
    const openDialogs = [...root.querySelectorAll("dialog[open], [role='dialog']")];
    expect(openDialogs.filter((el) => matchesDialogName(el, options.dialogName!))).toEqual([]);
  } else {
    expect(root.querySelector("dialog[open], [role='dialog']")).toBeNull();
  }
  expect(root.querySelector("[aria-busy='true'], .mp-spinner")).toBeNull();

  if (options.expectSteppedAside) {
    options.expectSteppedAside();
  }

  await options.fail();
  await waitFor(async () => {
    await options.expectAfterFailure();
  });
}
