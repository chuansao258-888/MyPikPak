import { useCallback, useEffect, useRef, useState } from "react";
import { Button, Dialog, FormField } from "../../../components";
import type { PickerFolder } from "../../../components";
import { Truncate } from "../../../components/Truncate";
import {
  PACK_FROM_SHARED_NAME,
  type ClipPopupShare,
  type ClipShareOpenResult,
  type ClipShareSaveResult,
} from "../../../domain/clipboard";
import type { CloudTarget } from "../../../domain/cloud";
import { formatByteSize } from "../../../domain/format";
import { parsePortError, passcodeRefusal } from "../../../domain/portError";
import { resolveMessage, zhCN } from "../../../locales/zh-CN";
import { ClipboardCardCover } from "./ClipboardCardCover";
import { ClipboardLinkText } from "./ClipboardLinkText";
import { ClipboardTargetPicker } from "./ClipboardTargetPicker";
import { ClipboardTargetRow } from "./ClipboardTargetRow";

const labels = zhCN.clipboard;

export interface ClipShareCardPort {
  openShare(input: {
    grantId: string;
    passcode?: string | null;
    expectedSessionId: string;
  }): Promise<ClipShareOpenResult>;
  saveShare(input: {
    grantId: string;
    passcode?: string | null;
    targetFolderId: string | null;
    stayInShared: boolean;
    requestId: string;
    expectedSessionId: string;
  }): Promise<ClipShareSaveResult>;
  viewShare(input: {
    grantId: string;
    expectedSessionId: string;
  }): Promise<void>;
}

export interface ClipShareCardInitialState {
  phase: "passcode" | "failed" | "partial" | "unknown" | "move_failed" | "unavailable";
  title?: string | null;
  itemCount?: number | null;
  sizeBytes?: number | null;
  passcode?: string | null;
  passcodeError?: string | null;
  target?: CloudTarget;
  stayInShared?: boolean;
  failureReason?: string | null;
  savedCount?: number;
  failedCount?: number;
  landedFolder?: { id: string | null; name: string } | null;
  unavailableReason?: "expired" | "revoked" | "not_found" | null;
}

export interface ClipShareSaveSubmit {
  grantId: string;
  title: string | null;
  itemCount: number | null;
  sizeBytes: number | null;
  passcode: string | null;
  target: CloudTarget;
  stayInShared: boolean;
}

export interface ClipboardShareCardProps {
  share: ClipPopupShare;
  sessionId: string;
  port: ClipShareCardPort;
  listFolders?: (input: {
    parentId: string | null;
    cursor?: string | null;
    expectedSessionId: string;
  }) => Promise<{ items: PickerFolder[]; nextCursor: string | null }>;
  onClose: () => void;
  onOpenFolder: (folderId: string | null, folderName: string) => void;
  /** LC-124 R1/R4/R6: hand the save order to the owner (workspace) or host (popup). */
  onSave?: (input: ClipShareSaveSubmit) => void;
  /** LC-124 R3: restore a failed/passcode/partial/unknown record without re-reading. */
  initialState?: ClipShareCardInitialState;
  /** LC-124 R6: error shown when a popup hand-over is refused. */
  handOverError?: string | null;
  onViewFiles?: () => void;
  titleId?: string;
  draggable?: boolean;
  pickerVariant?: "sheet" | "dialog";
}

type ShareCardPhase =
  | "reading"
  | "passcode"
  | "known"
  | "unavailable"
  | "open_failed"
  | "move_failed"
  | "partial"
  | "unknown"
  | "failed";

function formatShareMeta(itemCount: number | null, sizeBytes: number | null): string {
  const parts: string[] = [];
  if (sizeBytes !== null && sizeBytes >= 0) {
    parts.push(formatByteSize(sizeBytes, "file", labels.unknownSize, { compact: true }));
  }
  if (itemCount !== null) {
    parts.push(labels.fileCount(itemCount));
  }
  return parts.join(" · ");
}

function unavailableReasonText(reason: "expired" | "revoked" | "not_found"): string {
  return labels.shareUnavailableReasons[reason] ?? labels.shareUnavailableReasons.not_found ?? "";
}

function openFailureText(error: unknown): string {
  const parsed = parsePortError(error, { code: "", messageKey: "" });
  return resolveMessage(parsed.messageKey, labels.shareOpenFailedFallback);
}

/**
 * LC-115 R4 / LC-124 R3/R4/R6: share-link card shared by the popup window and
 * the in-page dialog. Neither the share code nor the link is rendered anywhere.
 * Waiting and success phases are removed: pressing 「转存到网盘」 hands off to
 * the app owner (or popup hand-over) and closes immediately.
 */
// reuse-ignore: clipboard share card for popup and in-page dialog, unrelated to FolderPickerDialog
export function ClipboardShareCard({
  share,
  sessionId,
  port,
  listFolders,
  onClose,
  onOpenFolder,
  onSave,
  initialState,
  handOverError = null,
  onViewFiles,
  titleId,
  draggable = false,
  pickerVariant,
}: ClipboardShareCardProps) {
  const [phase, setPhase] = useState<ShareCardPhase>(initialState?.phase ?? "reading");
  const [shareTitle, setShareTitle] = useState<string | null>(initialState?.title ?? null);
  const [itemCount, setItemCount] = useState<number | null>(initialState?.itemCount ?? null);
  const [sizeBytes, setSizeBytes] = useState<number | null>(initialState?.sizeBytes ?? null);
  const [needsPasscode, setNeedsPasscode] = useState(initialState?.phase === "passcode");
  const [passcode, setPasscode] = useState(initialState?.passcode ?? "");
  const [passcodeError, setPasscodeError] = useState<string | null>(initialState?.passcodeError ?? null);
  const [unavailableReason, setUnavailableReason] = useState<"expired" | "revoked" | "not_found" | null>(
    initialState?.unavailableReason ?? null,
  );
  const [failureReason, setFailureReason] = useState<string | null>(initialState?.failureReason ?? null);
  const [viewError, setViewError] = useState<string | null>(null);
  const [target, setTarget] = useState<CloudTarget>(
    initialState?.target ?? { id: null, name: PACK_FROM_SHARED_NAME },
  );
  const [stayInShared, setStayInShared] = useState(initialState?.stayInShared ?? true);
  const [choosingTarget, setChoosingTarget] = useState(false);
  const [viewBusy, setViewBusy] = useState(false);

  const mounted = useRef(true);
  const requestSeq = useRef(0);
  const passcodeInputRef = useRef<HTMLInputElement>(null);
  const hasKnownMeta = initialState !== undefined;
  useEffect(() => {
    mounted.current = true;
    return () => { mounted.current = false; };
  }, []);

  const loadShare = useCallback(() => {
    const seq = ++requestSeq.current;
    setPhase("reading");
    setShareTitle(null);
    setItemCount(null);
    setSizeBytes(null);
    setNeedsPasscode(false);
    setPasscode("");
    setPasscodeError(null);
    setUnavailableReason(null);
    setFailureReason(null);
    setViewError(null);
    setViewBusy(false);

    void port
      .openShare({ grantId: share.grantId, expectedSessionId: sessionId })
      .then((result) => {
        if (!mounted.current || seq !== requestSeq.current) return;
        if (result.status === "ok") {
          setShareTitle(result.title);
          setItemCount(result.itemCount);
          setSizeBytes(result.sizeBytes);
          setNeedsPasscode(false);
          setPhase("known");
          return;
        }
        if (result.status === "passcode_required") {
          setNeedsPasscode(true);
          setPhase("passcode");
          return;
        }
        setUnavailableReason(result.reason);
        setPhase("unavailable");
      })
      .catch((error) => {
        if (!mounted.current || seq !== requestSeq.current) return;
        const refusal = passcodeRefusal(error);
        if (refusal) {
          setNeedsPasscode(true);
          if (refusal === "invalid") setPasscodeError(labels.sharePasscodeInvalid);
          setPhase("passcode");
          return;
        }
        setFailureReason(openFailureText(error));
        setPhase("open_failed");
      });
  }, [share.grantId, sessionId, port]);

  // R3: skip re-reading when restored with known share metadata or attention state.
  useEffect(() => {
    if (hasKnownMeta) return;
    loadShare();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [share.grantId, sessionId]);

  useEffect(() => {
    if (phase === "passcode") {
      passcodeInputRef.current?.focus();
    }
  }, [phase, passcodeError]);

  const dismiss = useCallback(() => {
    requestSeq.current += 1;
    onClose();
  }, [onClose]);

  const trimmedPasscode = passcode.trim();
  const passcodeMissing = needsPasscode && trimmedPasscode.length === 0;

  const handleSave = useCallback(() => {
    if (passcodeMissing || !onSave) return;
    // Saving wins over a 「查看文件」 that still runs: its late answer is dropped.
    requestSeq.current += 1;
    setViewBusy(false);
    setPasscodeError(null);
    setFailureReason(null);
    setViewError(null);
    onSave({
      grantId: share.grantId,
      title: shareTitle,
      itemCount,
      sizeBytes,
      passcode: needsPasscode ? trimmedPasscode : (trimmedPasscode || null),
      target,
      stayInShared,
    });
  }, [passcodeMissing, onSave, share.grantId, shareTitle, itemCount, sizeBytes, needsPasscode, trimmedPasscode, target, stayInShared]);

  const handleViewFiles = useCallback(async () => {
    if (viewBusy || passcodeMissing) return;
    const seq = ++requestSeq.current;
    setViewBusy(true);
    setPasscodeError(null);
    setViewError(null);
    try {
      if (needsPasscode) {
        const result = await port.openShare({
          grantId: share.grantId,
          passcode: trimmedPasscode,
          expectedSessionId: sessionId,
        });
        if (!mounted.current || seq !== requestSeq.current) return;
        if (result.status === "passcode_required") {
          setPasscodeError(labels.sharePasscodeInvalid);
          setPhase("passcode");
          setViewBusy(false);
          return;
        }
        if (result.status === "unavailable") {
          setUnavailableReason(result.reason);
          setPhase("unavailable");
          setViewBusy(false);
          return;
        }
        setShareTitle(result.title);
        setItemCount(result.itemCount);
        setSizeBytes(result.sizeBytes);
      }
      await port.viewShare({ grantId: share.grantId, expectedSessionId: sessionId });
      if (!mounted.current || seq !== requestSeq.current) return;
      onViewFiles?.();
    } catch (error) {
      if (!mounted.current || seq !== requestSeq.current) return;
      const refusal = passcodeRefusal(error);
      if (refusal) {
        setNeedsPasscode(true);
        setPasscodeError(refusal === "invalid" ? labels.sharePasscodeInvalid : labels.sharePasscodeRequired);
        setPhase("passcode");
      } else {
        setViewError(openFailureText(error));
      }
    } finally {
      if (mounted.current && seq === requestSeq.current) {
        setViewBusy(false);
      }
    }
  }, [viewBusy, passcodeMissing, needsPasscode, port, share.grantId, trimmedPasscode, sessionId, onViewFiles]);

  const handleRetry = useCallback(() => {
    if (viewError) {
      void handleViewFiles();
    } else {
      handleSave();
    }
  }, [viewError, handleViewFiles, handleSave]);

  const coverName = shareTitle || labels.shareDefaultName;
  const coverMeta =
    phase === "passcode"
      ? labels.sharePasscodeRequired
      : itemCount !== null
        ? formatShareMeta(itemCount, sizeBytes)
        : "";

  const landedName = initialState?.landedFolder?.name ?? target.name;
  const landedId = initialState?.landedFolder ? initialState.landedFolder.id : target.id;
  const unknownFolderId = initialState?.landedFolder?.id ?? null;
  const effectiveError = handOverError ?? viewError ?? failureReason;

  const titleText =
    phase === "unavailable"
      ? labels.shareUnavailableTitle
      : phase === "open_failed"
        ? labels.shareOpenFailedTitle
        : phase === "failed"
          ? labels.shareSaveFailedTitle
          : phase === "unknown"
            ? labels.shareUnknownTitle
            : phase === "partial"
              ? labels.sharePartialSaved(initialState?.savedCount ?? 0, initialState?.failedCount ?? 0)
              : phase === "move_failed"
                ? labels.shareMoveFailed(landedName, target.name)
                : labels.shareTitle;
  const subtitleText =
    phase === "unavailable" && unavailableReason
      ? unavailableReasonText(unavailableReason)
      : phase === "open_failed"
        ? effectiveError ?? labels.shareOpenFailedFallback
        : handOverError
          ? handOverError
          : viewError
            ? viewError
            : phase === "failed" || phase === "partial"
              ? effectiveError ?? labels.shareSaveFailed
              : phase === "unknown"
                ? labels.shareUnknownHint(PACK_FROM_SHARED_NAME)
                : null;
  const subtitleTone =
    phase === "unavailable"
    || phase === "open_failed"
    || phase === "failed"
    || phase === "partial"
    || viewError !== null
    || handOverError !== null
      ? "error"
      : "default";
  const showFolderRow =
    phase === "reading" || phase === "passcode" || phase === "known" || phase === "failed";

  return (
    <>
      <div className="mp-clipboard-link-card" data-state={phase}>
        <ClipboardCardCover
          phase={phase === "partial" || phase === "unknown" || phase === "move_failed" ? "result" : "confirm"}
          draggable={draggable}
          onClose={dismiss}
          closeLabel={zhCN.common.close}
          veil={
            <>
              <Truncate text={coverName} className="mp-clipboard-preview-name" />
              {coverMeta ? <span className="mp-clipboard-preview-meta">{coverMeta}</span> : null}
            </>
          }
        />
        <ClipboardLinkText
          title={titleText}
          subtitle={subtitleText}
          tone={subtitleTone}
          titleId={titleId}
          announce={
            phase === "unavailable"
            || phase === "open_failed"
            || phase === "failed"
            || phase === "partial"
            || phase === "unknown"
            || phase === "move_failed"
            || viewError !== null
            || handOverError !== null
          }
        />
      </div>

      {phase === "passcode" ? (
        <div className="mp-clipboard-share-passcode">
          <FormField
            label={labels.sharePasscodeField}
            value={passcode}
            error={passcodeError}
            inputRef={passcodeInputRef}
            autoFocus
            onChange={(value) => {
              setPasscode(value);
              if (passcodeError) setPasscodeError(null);
            }}
            onEnter={() => { handleSave(); }}
          />
        </div>
      ) : null}

      <div className="mp-clipboard-dialog-actions mp-clipboard-card-actions">
        {phase === "unavailable" ? (
          <Button variant="secondary" className="mp-clip-popup-close" onClick={dismiss}>
            {zhCN.common.close}
          </Button>
        ) : phase === "open_failed" ? (
          <>
            <Button
              data-dialog-confirm
              variant="primary"
              className="mp-clipboard-share-retry"
              onClick={loadShare}
            >
              {labels.popupRetry}
            </Button>
            <Button variant="secondary" className="mp-clip-popup-close" onClick={dismiss}>
              {zhCN.common.close}
            </Button>
          </>
        ) : phase === "partial" || phase === "unknown" || phase === "move_failed" ? (
          <>
            <Button
              data-dialog-confirm
              variant="primary"
              className="mp-clipboard-share-open-folder"
              onClick={() => onOpenFolder(
                phase === "unknown" ? unknownFolderId : landedId,
                phase === "unknown" ? PACK_FROM_SHARED_NAME : landedName,
              )}
            >
              {labels.shareOpenFolder}
            </Button>
            <Button variant="ghost" className="mp-clip-popup-close" onClick={dismiss}>
              {zhCN.common.close}
            </Button>
          </>
        ) : phase === "failed" ? (
          <>
            <Button
              data-dialog-confirm
              variant="primary"
              className="mp-clipboard-share-retry"
              onClick={handleRetry}
            >
              {labels.popupRetry}
            </Button>
            <Button
              variant="secondary"
              className="mp-clipboard-share-view"
              pending={viewBusy}
              disabled={viewBusy}
              onClick={() => { void handleViewFiles(); }}
            >
              {labels.shareViewFiles}
            </Button>
          </>
        ) : (
          <>
            <Button
              data-dialog-confirm
              variant="primary"
              className="mp-clipboard-share-save"
              disabled={passcodeMissing || phase === "reading"}
              onClick={handleSave}
            >
              {labels.shareSaveAction}
            </Button>
            <Button
              variant="secondary"
              className="mp-clipboard-share-view"
              pending={viewBusy}
              disabled={viewBusy || passcodeMissing || phase === "reading"}
              onClick={() => { void handleViewFiles(); }}
            >
              {labels.shareViewFiles}
            </Button>
          </>
        )}
      </div>

      {showFolderRow ? (
        <ClipboardTargetRow
          target={target}
          label={labels.shareTargetFolder}
          variant="plain"
          canChoose={Boolean(listFolders) && !viewBusy}
          onChoose={() => setChoosingTarget(true)}
        />
      ) : null}

      {choosingTarget && listFolders ? (
        <ClipboardTargetPicker
          sessionId={sessionId}
          listFolders={listFolders}
          variant={pickerVariant}
          onClose={() => setChoosingTarget(false)}
          onConfirm={(picked) => {
            setStayInShared(false);
            setTarget(picked);
          }}
        />
      ) : null}
    </>
  );
}

export interface ClipboardShareCardDialogProps extends ClipboardShareCardProps {
  open?: boolean;
}

/**
 * In-window dialog shell around `ClipboardShareCard` so the `Dialog` and its
 * confirming buttons stay together for KBD-2.
 */
export function ClipboardShareCardDialog({
  open = true,
  titleId = "mp-clipboard-share-title",
  onClose,
  ...cardProps
}: ClipboardShareCardDialogProps) {
  return (
    <Dialog
      open={open}
      labelledBy={titleId}
      className="mp-clipboard-dialog mp-clipboard-share-dialog"
      originElement={null}
      onClose={onClose}
    >
      <ClipboardShareCard {...cardProps} titleId={titleId} onClose={onClose} />
    </Dialog>
  );
}
