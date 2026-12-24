import { Channel } from "@tauri-apps/api/core";
import type { DriveChangeEvent, DrivePort } from "../features/files";
import { callIpc } from "./client";
import { commands } from "./commands";
import { logUiDiagnostic } from "./diagnostics";
import { type DriveChangeDto } from "./generated/bindings";

interface SessionFeed {
  sessionId: string;
  listeners: Map<symbol, (event: DriveChangeEvent) => void>;
  /** Null while no subscription is open: never opened, rejected, or closed. */
  channel: Channel<DriveChangeDto> | null;
}

/**
 * LC-2 / BRW-B12: the host keeps one drive-change forwarder per window, so a second
 * `drive_subscribe_changes` silences the first. This hub is the command's only caller: it opens
 * one channel per session and passes every event to every listener.
 */
export function createDriveChangeHub(): NonNullable<DrivePort["subscribeChanges"]> {
  let current: SessionFeed | null = null;

  const close = (feed: SessionFeed) => {
    if (feed.channel) feed.channel.onmessage = () => {};
    feed.channel = null;
  };

  const open = (feed: SessionFeed) => {
    const channel = new Channel<DriveChangeDto>((event) => {
      for (const [token, listener] of [...feed.listeners]) {
        // An earlier listener may have disposed this one while handling the same event.
        if (!feed.listeners.has(token)) continue;
        try {
          listener(event);
        } catch (error) {
          // The other listeners still get the event; the log keeps what Tauri would have rethrown.
          logUiDiagnostic("error", "ipc", `drive change listener failed: ${String(error)}`);
        }
      }
    });
    feed.channel = channel;
    // callIpc already bridged the rejection to the rolling log with the command name (ACL-1).
    // The listeners stay registered; the next subscriber opens the channel for all of them.
    void callIpc("drive_subscribe_changes", () =>
      commands.driveSubscribeChanges({ expectedSessionId: feed.sessionId }, channel)).catch(() => {
      if (feed.channel === channel) close(feed);
    });
  };

  return ({ expectedSessionId }, onEvent) => {
    if (current?.sessionId !== expectedSessionId) {
      if (current) close(current);
      current = { sessionId: expectedSessionId, listeners: new Map(), channel: null };
    }
    const feed = current;
    const token = Symbol();
    feed.listeners.set(token, onEvent);
    if (!feed.channel) open(feed);
    return () => {
      if (!feed.listeners.delete(token) || feed.listeners.size > 0) return;
      close(feed);
      if (current === feed) current = null;
    };
  };
}
