/**
 * UIF-10 / R29: the single keyboard shortcut registry. Feature code registers
 * shortcuts here instead of attaching window/document keydown listeners.
 *
 * Scopes: `window` (root window), `overlay` (top of the overlay layer stack,
 * wins over the root), `player` (player root) and `fallback` (only when nothing
 * else took the key). The same id may exist in different scopes; a conflict is
 * only the same scope + same canonical key.
 */

export const SHORTCUT_SCOPES = ["window", "overlay", "player", "fallback"] as const;
export type ShortcutScope = (typeof SHORTCUT_SCOPES)[number];

/** Dispatch precedence: overlay stack first, then player root, then window root, then the fallback. */
const SCOPE_PRIORITY: readonly ShortcutScope[] = ["overlay", "player", "window", "fallback"];

export type ShortcutPhase = "down" | "up";

export interface ShortcutEvent {
  id: string;
  scope: ShortcutScope;
  phase: ShortcutPhase;
  /** True on an OS auto-repeat keydown event. */
  repeat: boolean;
  /** True on the press phase, false on the release phase. */
  held: boolean;
  event: KeyboardEvent;
}

export type ShortcutHandler = (context: ShortcutEvent) => void;

export interface ShortcutDefinition {
  id: string;
  /** One or more key chords, e.g. `"Delete"`, `["ctrl+a", "mod+a"]`. */
  keys: string | readonly string[];
  handler: ShortcutHandler;
  scope?: ShortcutScope;
  /** Allow OS auto-repeat keydown events. Default false: fire once per press. */
  repeat?: boolean;
  /** Track the held key and deliver a `"up"` invocation on keyup. Default false. */
  hold?: boolean;
  enabled?: boolean;
  /** Call preventDefault when handled. Default true. */
  preventDefault?: boolean;
  /** Fire while focus is inside an input/textarea/select/contenteditable. Default false. */
  allowInEditable?: boolean;
}

export interface ShortcutConflict {
  scope: ShortcutScope;
  chord: string;
  existingId: string;
  incomingId: string;
}

export interface ShortcutInfo {
  id: string;
  scope: ShortcutScope;
  chords: readonly string[];
}

export interface ShortcutRegistration {
  readonly id: string;
  readonly scope: ShortcutScope;
  readonly conflicts: readonly ShortcutConflict[];
  unregister(): void;
}

export interface ShortcutRegistry {
  register(definition: ShortcutDefinition): ShortcutRegistration;
  getConflicts(): readonly ShortcutConflict[];
  list(): readonly ShortcutInfo[];
  isHeld(id: string, scope?: ShortcutScope): boolean;
  handleKeyDown(event: KeyboardEvent): boolean;
  handleKeyUp(event: KeyboardEvent): boolean;
  dispose(): void;
}

interface ParsedChord {
  canonical: string;
  key: string;
  ctrl: boolean;
  meta: boolean;
  alt: boolean;
  shift: boolean;
  mod: boolean;
}

interface ShortcutEntry {
  id: string;
  scope: ShortcutScope;
  definition: ShortcutDefinition;
  chords: readonly ParsedChord[];
}

interface HeldShortcut {
  entry: ShortcutEntry;
  chord: ParsedChord;
  pressEvent: KeyboardEvent;
}

const KEY_ALIASES: Readonly<Record<string, string>> = {
  esc: "escape",
  space: " ",
  spacebar: " ",
  del: "delete",
  return: "enter",
  up: "arrowup",
  down: "arrowdown",
  left: "arrowleft",
  right: "arrowright",
};

function normalizeKeyName(raw: string): string {
  const lower = raw.toLowerCase();
  return KEY_ALIASES[lower] ?? lower;
}

export function parseShortcutChord(chord: string): ParsedChord {
  const trimmed = chord.trim();
  // A literal "+" key (viewer zoom-in) would otherwise be split into an empty
  // modifier slot; accept it alone or as the trailing key of "ctrl++".
  const rawParts = trimmed === "+"
    ? ["+"]
    : trimmed === ""
      ? [chord]
      : trimmed.split("+").map((part) => part.trim());
  let keyRaw = rawParts.pop() ?? "";
  if (keyRaw === "" && rawParts.length > 0) keyRaw = "+";
  let ctrl = false;
  let meta = false;
  let alt = false;
  let shift = false;
  let mod = false;
  for (const part of rawParts) {
    const token = part.toLowerCase();
    if (token === "mod" || token === "primary" || token === "cmdorctrl") mod = true;
    else if (token === "ctrl" || token === "control") ctrl = true;
    else if (token === "meta" || token === "cmd" || token === "command") meta = true;
    else if (token === "alt" || token === "option") alt = true;
    else if (token === "shift") shift = true;
    else throw new Error(`Unknown shortcut modifier "${part}" in "${chord}"`);
  }
  const key = normalizeKeyName(keyRaw);
  if (!key) throw new Error(`Shortcut "${chord}" has no key`);
  const prefix: string[] = [];
  if (mod) prefix.push("mod");
  if (ctrl) prefix.push("ctrl");
  if (meta) prefix.push("meta");
  if (alt) prefix.push("alt");
  if (shift) prefix.push("shift");
  prefix.push(key);
  return { canonical: prefix.join("+"), key, ctrl, meta, alt, shift, mod };
}

function parsedChords(keys: string | readonly string[]): ParsedChord[] {
  const list = typeof keys === "string" ? [keys] : keys;
  return list.map(parseShortcutChord);

}

function matchesEvent(chord: ParsedChord, event: KeyboardEvent): boolean {
  if (normalizeKeyName(event.key) !== chord.key) return false;
  // Shifted symbols such as "+" arrive with shiftKey=true on most layouts; the
  // key itself already encodes the shift, so only compare shift when the chord
  // names it explicitly or the key is alphanumeric.
  const shiftedSymbol = chord.key === "+" && !chord.shift;
  if (event.altKey !== chord.alt || (!shiftedSymbol && event.shiftKey !== chord.shift)) return false;
  if (chord.mod) {
    if (!event.ctrlKey && !event.metaKey) return false;
  } else if (event.ctrlKey !== chord.ctrl || event.metaKey !== chord.meta) {
    return false;
  }
  return true;
}

const EDITABLE_SELECTOR = "input, textarea, select, [contenteditable='true']";

function isEditableTarget(target: EventTarget | null): boolean {
  if (!target) return false;
  const closest = (target as { closest?: unknown }).closest;
  if (typeof closest !== "function") return false;
  return (target as Element).closest(EDITABLE_SELECTOR) !== null;
}

function entryKey(scope: ShortcutScope, id: string): string {
  return `${scope}\u0000${id}`;
}

export function createShortcutRegistry(): ShortcutRegistry {
  const entries = new Map<string, ShortcutEntry>();
  const held = new Map<ShortcutEntry, HeldShortcut>();
  const conflicts: ShortcutConflict[] = [];
  let attachedWindow: Window | null = null;

  const onKeyDown = (event: KeyboardEvent) => {
    handleKeyDown(event);
  };
  const onKeyUp = (event: KeyboardEvent) => {
    handleKeyUp(event);
  };
  const onBlur = () => {
    for (const hold of [...held.values()]) {
      held.delete(hold.entry);
      hold.entry.definition.handler({
        id: hold.entry.id,
        scope: hold.entry.scope,
        phase: "up",
        repeat: false,
        held: false,
        event: hold.pressEvent,
      });
    }
  };

  const attach = () => {
    if (attachedWindow || typeof window === "undefined") return;
    attachedWindow = window;
    attachedWindow.addEventListener("keydown", onKeyDown);
    attachedWindow.addEventListener("keyup", onKeyUp);
    attachedWindow.addEventListener("blur", onBlur);
  };

  const detach = () => {
    if (!attachedWindow) return;
    attachedWindow.removeEventListener("keydown", onKeyDown);
    attachedWindow.removeEventListener("keyup", onKeyUp);
    attachedWindow.removeEventListener("blur", onBlur);
    attachedWindow = null;
  };

  const findMatch = (event: KeyboardEvent): HeldShortcut | null => {
    for (const scope of SCOPE_PRIORITY) {
      for (const entry of entries.values()) {
        if (entry.scope !== scope || entry.definition.enabled === false) continue;
        if (!entry.definition.allowInEditable && isEditableTarget(event.target)) continue;
        const chord = entry.chords.find((candidate) => matchesEvent(candidate, event));
        if (chord) return { entry, chord, pressEvent: event };
      }
    }
    return null;
  };

  function handleKeyDown(event: KeyboardEvent): boolean {
    if (event.defaultPrevented || event.isComposing) return false;
    const match = findMatch(event);
    if (!match) return false;
    const { entry, chord } = match;
    if (event.repeat && !entry.definition.repeat) return false;
    if (entry.definition.preventDefault !== false) event.preventDefault();
    if (entry.definition.hold && !event.repeat && !held.has(entry)) {
      held.set(entry, { entry, chord, pressEvent: event });
    }
    entry.definition.handler({
      id: entry.id,
      scope: entry.scope,
      phase: "down",
      repeat: event.repeat,
      held: true,
      event,
    });
    return true;
  }

  function handleKeyUp(event: KeyboardEvent): boolean {
    for (const [entry, hold] of held) {
      if (!matchesEvent(hold.chord, event)) continue;
      held.delete(entry);
      if (entry.definition.preventDefault !== false) event.preventDefault();
      entry.definition.handler({
        id: entry.id,
        scope: entry.scope,
        phase: "up",
        repeat: false,
        held: false,
        event,
      });
      return true;
    }
    return false;
  }

  const register = (definition: ShortcutDefinition): ShortcutRegistration => {
    const id = definition.id;
    const scope = definition.scope ?? "window";
    const chords = parsedChords(definition.keys);
    const found: ShortcutConflict[] = [];
    for (const chord of chords) {
      for (const existing of entries.values()) {
        if (existing.scope !== scope || existing.id === id) continue;
        for (const existingChord of existing.chords) {
          if (existingChord.canonical !== chord.canonical) continue;
          const conflict: ShortcutConflict = {
            scope,
            chord: chord.canonical,
            existingId: existing.id,
            incomingId: id,
          };
          if (!found.some((c) => c.scope === conflict.scope && c.chord === conflict.chord && c.existingId === conflict.existingId)) {
            found.push(conflict);
          }
        }
      }
    }
    if (found.length > 0) {
      conflicts.push(...found);
      return { id, scope, conflicts: found, unregister: () => undefined };
    }
    const key = entryKey(scope, id);
    const previous = entries.get(key);
    if (previous) {
      held.delete(previous);
      entries.delete(key);
    }
    const entry: ShortcutEntry = { id, scope, definition, chords };
    entries.set(key, entry);
    attach();
    let active = true;
    return {
      id,
      scope,
      conflicts: [],
      unregister: () => {
        if (!active) return;
        active = false;
        if (entries.get(key) === entry) entries.delete(key);
        held.delete(entry);
        if (entries.size === 0) detach();
      },
    };
  };

  const dispose = () => {
    entries.clear();
    held.clear();
    detach();
  };

  return {
    register,
    getConflicts: () => [...conflicts],
    list: () =>
      [...entries.values()].map((entry) => ({
        id: entry.id,
        scope: entry.scope,
        chords: entry.chords.map((chord) => chord.canonical),
      })),
    isHeld: (id, scope = "window") => {
      const entry = entries.get(entryKey(scope, id));
      return entry !== undefined && held.has(entry);
    },
    handleKeyDown,
    handleKeyUp,
    dispose,
  };
}

/** Shared registry used by `useShortcut`; listeners attach lazily on first registration. */
export const shortcutRegistry = createShortcutRegistry();
