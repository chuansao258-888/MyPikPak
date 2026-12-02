import type { ClipboardPort } from "../features/clipboard";
import { callIpc } from "./client";
import { commands } from "./generated/bindings";

export function createClipboardAdapter(): { clipboardPort: ClipboardPort } {
  return {
    clipboardPort: {
      readShare: (input) =>
        callIpc(() => commands.cloudReadClipboardShare(input)).then(
          (dto) => (dto ? { url: dto.url, passcode: dto.passcode ?? null } : null),
        ),
    },
  };
}
