import "@testing-library/jest-dom/vitest";
import { afterEach } from "vitest";

// KBD-3 remembers which keys are down. Most tests send a keydown without its keyup, so every
// test leaves the window as a user who switched away does: no key stays pressed.
afterEach(() => {
  if (typeof window !== "undefined") window.dispatchEvent(new Event("blur"));
});
