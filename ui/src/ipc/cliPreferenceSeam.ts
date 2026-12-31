/**
 * CLI-R2 seam: the generated bindings do not carry the preference 「cliEnabled」
 * yet. This file is the only place that names its wire key. A backend that does
 * not offer it sends no entry, so the switch is not shown. Once the bindings
 * list the key, delete this file and use the generated type.
 */
import type { PreferenceKey } from "../features/settings";
import type { PreferenceKey as IpcPreferenceKey } from "./generated/bindings";

export const CLI_PREFERENCE_WIRE_KEY = "cliEnabled" as IpcPreferenceKey;

export function toWirePreferenceKey(key: PreferenceKey): IpcPreferenceKey {
  return key === "cliEnabled" ? CLI_PREFERENCE_WIRE_KEY : key;
}
