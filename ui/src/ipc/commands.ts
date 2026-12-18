import { commands as generatedCommands } from "./generated/bindings";
import { preflightIpcArguments } from "./payload";

/**
 * Generated command wrappers guarded by the callIpc payload preflight. Every
 * adapter imports `commands` from here so dev/test builds reject DOM nodes,
 * functions and cycles before Tauri serializes the request.
 */
export const commands = new Proxy(generatedCommands, {
  get(target, property, receiver) {
    const value = Reflect.get(target, property, receiver);
    if (typeof value !== "function") return value;
    const command = typeof property === "string" ? property : "unknown";
    return (...args: unknown[]) => {
      preflightIpcArguments(args, command);
      return (value as (...inner: unknown[]) => unknown)(...args);
    };
  },
}) as typeof generatedCommands;
