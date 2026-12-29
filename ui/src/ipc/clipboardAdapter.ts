import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
import type { ClipShareCardPort, ClipboardMagnetHit, ClipboardPort } from "../features/clipboard";
import type {
  ClipPopupHandOverInput,
  ClipPopupPayload,
  ClipPopupSaveOrder,
  ClipShareOpenResult,
  ClipShareSaveResult,
} from "../domain/clipboard";
import type { CloudAdmissionItem, CloudLinkPreview } from "../domain/cloud";
import { callIpc } from "./client";
import { mapLinkPreview } from "./cloudAdapter";
import { commands } from "./commands";
import {
  type ClipPopupOpenFolderEventDto,
  type ClipPopupShareDto,
  type ClipShareOpenEventDto,
  type ClipboardMagnetHitDto,
} from "./generated/bindings";

/** MAG-1c: the desktop emits this after a warm-start `magnet:` handoff. */
const EXTERNAL_MAGNET_EVENT = "external_magnet_received";
/** R-CLD1: the desktop's single clipboard detector hands a focused-main hit. */
const LINK_HIT_EVENT = "clipboard://link-hit";
/** R-CLD2: summary 「在主窗口查看」 prefills the create dialog. */
const OPEN_CREATE_EVENT = "clipboard://open-create";
/** LC-115 R1: the Rust detector hands a share hit to a focused workspace. */
const SHARE_HIT_EVENT = "clipboard://share-hit";
/** LC-115: popup 「查看文件」 hands the share to the workspace. */
const OPEN_SHARE_EVENT = "clipboard://open-share";
/** LC-115: popup 「查看文件夹」 opens a folder in the workspace. */
const OPEN_FOLDER_EVENT = "clipboard://open-folder";
/** LC-124 R6: popup handed a save order over to the workspace. */
const SAVE_ORDER_EVENT = "clipboard://save-order";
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
          (dto) => (dto ? { grantId: dto.grantId, hasPasscode: dto.hasPasscode } : null),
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
      subscribeShareHit: (onHit) =>
        subscribeEvent<ClipPopupShareDto>(SHARE_HIT_EVENT, (dto) => {
          onHit({ grantId: dto.grantId, hasPasscode: dto.hasPasscode });
        }),
      subscribeOpenShare: (onOpen) =>
        subscribeEvent<ClipShareOpenEventDto>(OPEN_SHARE_EVENT, (dto) => {
          onOpen({ shareCode: dto.shareCode, passcode: dto.passcode ?? null });
        }),
      subscribeOpenFolder: (onOpen) =>
        subscribeEvent<ClipPopupOpenFolderEventDto>(OPEN_FOLDER_EVENT, (dto) => {
          onOpen({ folderId: dto.folderId ?? null, folderName: dto.folderName });
        }),
      takeSaveOrders: (input): Promise<ClipPopupSaveOrder[]> =>
        callIpc("clip_popup_take_save_orders", () => commands.clipPopupTakeSaveOrders(input)).then((dtos) =>
          dtos.map((dto): ClipPopupSaveOrder => dto.kind === "links"
            ? {
                kind: "links",
                sessionId: dto.sessionId,
                items: dto.items.map(toMagnetHit).filter((hit): hit is ClipboardMagnetHit => hit !== null),
                targetFolderId: dto.targetFolderId ?? null,
                targetFolderName: dto.targetFolderName,
              }
            : {
                kind: "share",
                sessionId: dto.sessionId,
                share: { grantId: dto.share.grantId, hasPasscode: dto.share.hasPasscode },
                title: dto.title ?? null,
                itemCount: dto.itemCount ?? null,
                sizeBytes: dto.sizeBytes ?? null,
                passcode: dto.passcode ?? null,
                targetFolderId: dto.targetFolderId ?? null,
                targetFolderName: dto.targetFolderName,
                stayInShared: dto.stayInShared,
              }),
        ),
      subscribeSaveOrder: (onOrder) =>
        subscribeEvent(SAVE_ORDER_EVENT, () => onOrder(), onOrder),
      saveAnnounce: (input) =>
        callIpc("save_announce", () => commands.saveAnnounce(input)).then(() => undefined),
    },
  };
}

// reuse-ignore: IPC adapter factory for ClipShareCardPort, unrelated to ClipShareSaveResult DTO
export function createClipShareCardAdapter(): ClipShareCardPort {
  return {
    openShare: (input): Promise<ClipShareOpenResult> =>
      callIpc("clip_share_open", () => commands.clipShareOpen(input)).then((dto) => {
        if (dto.status === "ok") {
          return {
            status: "ok",
            title: dto.title ?? null,
            itemCount: dto.itemCount,
            sizeBytes: dto.sizeBytes ?? null,
          };
        }
        return dto;
      }),
    saveShare: (input): Promise<ClipShareSaveResult> =>
      callIpc("clip_share_save", () => commands.clipShareSave(input)).then((dto) => {
        let failedCount = 0;
        let unknownCount = 0;
        let firstFailureCode: string | null = null;
        for (const item of dto.results) {
          if (item.outcome === "failed") {
            failedCount += 1;
            if (firstFailureCode === null && item.code) firstFailureCode = item.code;
          } else if (item.outcome === "unknown") {
            unknownCount += 1;
          }
        }
        return {
          savedCount: dto.savedCount,
          failedCount,
          unknownCount,
          firstFailureCode,
          targetPathLabel: dto.targetPathLabel,
          landedFolder: dto.landedFolder
            ? { id: dto.landedFolder.id ?? null, name: dto.landedFolder.name }
            : null,
          moveFailed: dto.moveFailed,
        };
      }),
    viewShare: (input) =>
      callIpc("clip_share_view", () => commands.clipShareView(input)).then(() => undefined),
  };
}

/**
 * CLD-POP-5: everything the `clip-popup-*` window needs from the IPC layer.
 * Kept here so `src/app/ClipPopupApp.tsx` imports no Tauri API or generated
 * bindings directly (FE-AC-09).
 */
export interface ClipPopupAppPort extends ClipShareCardPort {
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
  openFolder(input: { folderId: string | null; folderName: string }): Promise<void>;
  /** LC-124 R6: hand a popup's save order over to the workspace before closing. */
  handOver(input: ClipPopupHandOverInput): Promise<void>;
  /** CLD-PV-2: one third-party preview per single-link grant. */
  linkPreview(input: { expectedSessionId: string; grantId: string }): Promise<CloudLinkPreview>;
  /** F2: the reused summary window was handed a new payload; reload it. */
  subscribePayloadUpdated(onUpdated: () => void): () => void;
  close(): void;
}

export function createClipPopupAdapter(): ClipPopupAppPort {
  const sharePort = createClipShareCardAdapter();
  return {
    ...sharePort,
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
    openFolder: (input) =>
      callIpc("clip_popup_open_folder", () => commands.clipPopupOpenFolder(input)).then(() => undefined),
    handOver: (input) =>
      callIpc("clip_popup_hand_over", () => commands.clipPopupHandOver(input)).then(() => undefined),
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
