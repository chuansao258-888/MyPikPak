import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
import type { CloseRequest, WindowClosePort } from "../domain/windowClose";
import { callIpc } from "./client";
import { commands } from "./commands";
import { type CloseRequestedEventDto } from "./generated/bindings";

function isCloseRequest(value: unknown): value is CloseRequestedEventDto {
  if (typeof value !== "object" || value === null) return false;
  const request = value as Record<string, unknown>;
  return Number.isInteger(request.generation) && (request.generation as number) > 0 &&
    Number.isInteger(request.activeCount) && (request.activeCount as number) >= 0;
}

export function createWindowCloseAdapter(): { windowClosePort: WindowClosePort } {
  const window = getCurrentWebviewWindow();
  const windowClosePort: WindowClosePort = {
    subscribe(onRequest) {
      let disposed = false;
      let unlisten: (() => void) | undefined;
      void window.listen<unknown>("close_requested", (event) => {
        if (!disposed && isCloseRequest(event.payload)) onRequest(event.payload as CloseRequest);
      }).then((removeListener) => {
        if (disposed) removeListener();
        else unlisten = removeListener;
      }).catch(() => undefined);
      return () => {
        disposed = true;
        unlisten?.();
      };
    },
    ack: (generation) => callIpc("window_ack_close_request", () => commands.windowAckCloseRequest({ generation })).then(() => undefined),
    confirm: (generation) => callIpc("window_confirm_close", () => commands.windowConfirmClose({ generation })).then(() => undefined),
    cancel: (generation) => callIpc("window_cancel_close", () => commands.windowCancelClose({ generation })).then(() => undefined),
  };
  return { windowClosePort };
}
