import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
import type { ClipboardMagnetHit, ClipboardPort } from "../features/clipboard";
import type { ClipPopupPayload } from "../domain/clipboard";
import type { CloudAdmissionItem, CloudLinkPreview } from "../domain/cloud";
import { callIpc } from "./client";
import { mapLinkPreview } from "./cloudAdapter";
import { commands } from "./commands";
import { type ClipboardMagnetHitDto } from "./generated/bindings";

/** MAG-1c: the desktop emits this after a warm-start `magnet:` handoff. */
const EXTERNAL_MAGNET_EVENT = "external_magnet_received";
/** R-CLD1: the desktop's single clipboard detector hands a focused-main hit. */
const LINK_HIT_EVENT = "clipboard://link-hit";
/** R-CLD2: summary 「在主窗口查看」 prefills the create dialog. */
const OPEN_CREATE_EVENT = "clipboard://open-create";
/** F2: a reused summary window reloads its replaced payload on this event. */
const POPUP_PAYLOAD_UPDATED_EVENT = "clip-popup://payload-updated";

function subscribeEvent<TPayload>(
  event: string,
  onPayload: (payload: TPayload) => void,
  onRegistered?: () => void,
): () => void {
  let cancelled = false;
  let unlisten: (() => void) | undefined;
  try {
    void getCurrentWebviewWindow()
      .listen<TPayload>(event, (incoming) => {
        if (!cancelled) onPayload(incoming.payload);
      })
      .then((stop) => {
        if (cancelled) {
          stop();
          return;
        }
        unlisten = stop;
        // LNK-2: tell the hook the listener is live so a link queued between
        // the cold take and this registration is not missed.
        onRegistered?.();
      })
      .catch(() => undefined);
  } catch {
    // Non-Tauri unit test and preview environments have no webview window.
  }
  return () => {
    cancelled = true;
    unlisten?.();
  };
}

export function createClipboardAdapter(): { clipboardPort: ClipboardPort } {
  return {
    clipboardPort: {
      readShare: (input) =>
        callIpc("cloud_read_clipboard_share", () => commands.cloudReadClipboardShare(input)).then(
          (dto) => (dto ? { url: dto.url, passcode: dto.passcode ?? null } : null),
        ),
      detectMagnet: (input) =>
        callIpc("cloud_detect_clipboard_magnet", () => commands.cloudDetectClipboardMagnet(input)).then(toMagnetHit),
      takePendingMagnet: (input) =>
        callIpc("cloud_take_pending_magnet", () => commands.cloudTakePendingMagnet(input)).then(toMagnetHit),
      subscribeExternalMagnet: (onReceived) =>
        subscribeEvent(EXTERNAL_MAGNET_EVENT, () => onReceived(), onReceived),
      subscribeLinkHit: (onHit) =>
        subscribeEvent<ClipboardMagnetHitDto>(LINK_HIT_EVENT, (dto) => {
          const hit = toMagnetHit(dto);
          if (hit) onHit(hit);
        }),
      subscribeOpenCreate: (onHits) =>
        subscribeEvent<ClipboardMagnetHitDto[]>(OPEN_CREATE_EVENT, (dtos) => {
          onHits(dtos.map(toMagnetHit).filter((hit): hit is ClipboardMagnetHit => hit !== null));
        }),
    },
  };
}

/**
 * CLD-POP-5: everything the `clip-popup-*` window needs from the IPC layer.
 * Kept here so `src/app/ClipPopupApp.tsx` imports no Tauri API or generated
 * bindings directly (FE-AC-09).
 */
export interface ClipPopupAppPort {
  load(): Promise<{ payload: ClipPopupPayload; sessionId: string; accountKey: string } | null>;
  createTasks(input: {
    expectedSessionId: string;
    requestId: string;
    targetFolderId: string | null;
    lines: { index: number; kind: "magnet" | "url"; grantId: string; operationId: string }[];
  }): Promise<CloudAdmissionItem[]>;
  listFolders(input: {
    parentId: string | null;
    cursor?: string | null;
    expectedSessionId: string;
  }): Promise<{ items: { id: string; name: string }[]; nextCursor: string | null }>;
  openMain(): Promise<void>;
  /** CLD-PV-2: one third-party preview per single-link grant. */
  linkPreview(input: { expectedSessionId: string; grantId: string }): Promise<CloudLinkPreview>;
  /** F2: the reused summary window was handed a new payload; reload it. */
  subscribePayloadUpdated(onUpdated: () => void): () => void;
  close(): void;
}

export function createClipPopupAdapter(): ClipPopupAppPort {
  return {
    async load() {
      const [payload, projection] = await Promise.all([
        callIpc("clip_popup_payload", () => commands.clipPopupPayload()),
        callIpc("session_get", () => commands.sessionGet()),
      ]);
      if (!projection.session) return null;
      const { sessionId, accountLabel } = projection.session;
      // LNK-4: the remembered folder is keyed per account; an empty label falls
      // back to the session id.
      return { payload, sessionId, accountKey: accountLabel || sessionId };
    },
    createTasks: (input) =>
      callIpc("cloud_create_tasks", () => commands.cloudCreateTasks(input)).then((items) =>
        items.map((item) => ({
          index: item.index,
          operationId: item.operationId,
          taskId: item.taskId ?? null,
          errorCode: item.errorCode ?? null,
          outcome: item.outcome,
          fileName: item.fileName ?? null,
          fileSize: item.fileSize ?? null,
          thumbnailPreviewUrl: item.thumbnailPreviewUrl ?? null,
        })),
      ),
    listFolders: (input) =>
      callIpc("drive_list_folders", () => commands.driveListFolders(input)).then((page) => ({
        items: page.items.map((item) => ({ id: item.id, name: item.name })),
        nextCursor: page.nextCursor ?? null,
      })),
    openMain: () => callIpc("clip_popup_open_main", () => commands.clipPopupOpenMain()).then(() => undefined),
    linkPreview: (input) => callIpc("cloud_link_preview", () => commands.cloudLinkPreview(input)).then(mapLinkPreview),
    subscribePayloadUpdated: (onUpdated) =>
      subscribeEvent(POPUP_PAYLOAD_UPDATED_EVENT, () => onUpdated()),
    close() {
      void getCurrentWebviewWindow().close().catch(() => undefined);
    },
  };
}

function toMagnetHit(dto: ClipboardMagnetHitDto | null): ClipboardMagnetHit | null {
  return dto
    ? { kind: dto.kind, grantId: dto.grantId, fingerprint: dto.fingerprint, displayName: dto.displayName }
    : null;
}
