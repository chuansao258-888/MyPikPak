import "@testing-library/jest-dom/vitest";
import { afterEach, beforeEach } from "vitest";

// KBD-3 remembers which keys are down. Most tests send a keydown without its keyup, so every
// test leaves the window as a user who switched away does: no key stays pressed.
afterEach(() => {
  if (typeof window !== "undefined") window.dispatchEvent(new Event("blur"));
});

// Two siblings with one key: React shows one of them again and again. It only writes that to the console.
let doubledKeys: string[] = [];
const report = console.error;
beforeEach(() => {
  doubledKeys = [];
  console.error = (...args: unknown[]) => {
    if (String(args[0]).includes("two children with the same key")) doubledKeys.push(args.slice(1).map(String).join(" "));
    report(...args);
  };
});
afterEach(() => {
  console.error = report;
  if (doubledKeys.length > 0) throw new Error(`Two siblings have the same React key: ${doubledKeys[0]}`);
});
