/** KBD-3: tells the press that is still held from a new one, whatever element has the focus. */
const heldPresses = new Map<string, number>();
let presses = 0;
let lastInputWasKey = false;

if (typeof window !== "undefined") {
  // Capture phase: a component that keeps a key to itself must not hide it from here.
  window.addEventListener("keydown", (event) => {
    lastInputWasKey = true;
    // A keyup can get lost without a blur; only a repeat belongs to the press before it.
    if (!event.repeat || !heldPresses.has(event.key)) heldPresses.set(event.key, ++presses);
  }, true);
  window.addEventListener("pointerdown", () => { lastInputWasKey = false; }, true);
  window.addEventListener("keyup", (event) => { heldPresses.delete(event.key); }, true);
  window.addEventListener("blur", () => { heldPresses.clear(); });
}

/** The press `key` is held in right now, or null when it is up. */
export function heldPress(key: string): number | null {
  return heldPresses.get(key) ?? null;
}

/** UI-45: whether the user is working with the keyboard or the pointer right now. */
export const isKeyboardInUse = (): boolean => lastInputWasKey;
