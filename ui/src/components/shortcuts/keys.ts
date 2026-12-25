/** One shortcut as the registry, the tooltip and assistive technology each write it. */
export interface KeyBinding {
  /** Chords for `useShortcut`. */
  chords: readonly string[];
  /** What the tooltip names: the first chord as printed on the keys. */
  hint: string;
  /** `aria-keyshortcuts` value; several alternatives are separated by a space. */
  aria: string;
}

/** KBD-1, KBD-4: the keys that work anywhere on a page (registered by `usePagePanel`). */
export const PAGE_KEYS = {
  selectAll: { chords: ["mod+a"], hint: "Ctrl+A", aria: "Control+A" },
  remove: { chords: ["Delete"], hint: "Delete", aria: "Delete" },
  rename: { chords: ["F2"], hint: "F2", aria: "F2" },
  refresh: { chords: ["F5", "mod+r"], hint: "F5", aria: "F5 Control+R" },
  newFolder: { chords: ["mod+shift+n"], hint: "Ctrl+Shift+N", aria: "Control+Shift+N" },
  back: { chords: ["Backspace", "alt+arrowleft"], hint: "Alt+←", aria: "Backspace Alt+ArrowLeft" },
} as const satisfies Record<string, KeyBinding>;

/** The keys of the workspace itself. */
export const WORKSPACE_KEYS = {
  search: { chords: ["mod+f"], hint: "Ctrl+F", aria: "Control+F" },
  settings: { chords: ["mod+,"], hint: "Ctrl+,", aria: "Control+," },
} as const satisfies Record<string, KeyBinding>;
