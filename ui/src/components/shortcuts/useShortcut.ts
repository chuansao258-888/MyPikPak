import { useEffect, useRef } from "react";
import {
  shortcutRegistry,
  type ShortcutDefinition,
  type ShortcutHandler,
  type ShortcutRegistry,
  type ShortcutScope,
} from "./registry";

export interface UseShortcutOptions {
  scope?: ShortcutScope;
  repeat?: boolean;
  hold?: boolean;
  enabled?: boolean;
  preventDefault?: boolean;
  allowInEditable?: boolean;
  registry?: ShortcutRegistry;
}

/**
 * Registers a shortcut in the shared registry for the component lifetime.
 * The latest handler is always invoked without re-registering on re-render.
 */
export function useShortcut(
  id: string,
  keys: string | readonly string[],
  handler: ShortcutHandler,
  options: UseShortcutOptions = {},
): void {
  const handlerRef = useRef(handler);
  handlerRef.current = handler;
  const {
    scope = "window",
    repeat = false,
    hold = false,
    enabled = true,
    preventDefault = true,
    allowInEditable = false,
    registry = shortcutRegistry,
  } = options;
  const keySignature = typeof keys === "string" ? keys : keys.join("\u0000");

  useEffect(() => {
    if (!enabled) return undefined;
    const definition: ShortcutDefinition = {
      id,
      scope,
      repeat,
      hold,
      preventDefault,
      allowInEditable,
      keys: typeof keys === "string" ? keys : [...keys],
      handler: (context) => handlerRef.current(context),
    };
    const registration = registry.register(definition);
    return () => registration.unregister();
    // keySignature tracks array contents without re-registering per render.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [id, keySignature, scope, repeat, hold, enabled, preventDefault, allowInEditable, registry]);
}
