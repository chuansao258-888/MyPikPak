import { createContext, useContext } from "react";
import type { KeyBinding } from "./keys";

/** How a tooltip writes a key behind its label. Components carry no copy, so the app supplies it. */
export type KeyHintFormat = (label: string, key: string) => string;

export const KeyHintFormatContext = createContext<KeyHintFormat>((label, key) => `${label} (${key})`);

export interface KeyHintProps {
  title: string;
  "aria-keyshortcuts": string;
}

/** KBD-5: the tooltip names the key; the accessible name of the control stays the plain label. */
export function useKeyHint(): (label: string, binding: KeyBinding) => KeyHintProps {
  const format = useContext(KeyHintFormatContext);
  return (label, binding) => ({ title: format(label, binding.hint), "aria-keyshortcuts": binding.aria });
}
