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
import { newRequestId } from "../../../domain/id";
import { parsePortError, portErrorCode, passcodeRefusal, shareUnavailableReason } from "../../../domain/portError";
import { resolveMessage, zhCN } from "../../../locales/zh-CN";
import { ClipboardCardCover } from "./ClipboardCardCover";
import { ClipboardLinkText } from "./ClipboardLinkText";
import { ClipboardTargetPicker } from "./ClipboardTargetPicker";
import { ClipboardTargetRow } from "./ClipboardTargetRow";
import { useAutoCloseCountdown } from "../hooks/useAutoCloseCountdown";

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
  onViewFiles?: () => void;
  titleId?: string;
  draggable?: boolean;
  pickerVariant?: "sheet" | "dialog";
  /** Popup auto-closes after saving with a countdown button. */
  autoClose?: boolean;
  closeDelayMs?: number;
}

type ShareCardPhase =
  | "reading"
  | "passcode"
  | "known"
  | "unavailable"
  | "open_failed"
  | "saving"
  | "saved"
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

function saveFailureText(code: string | null): string {
  if (!code) return labels.shareSaveFailed;
  return labels.shareSaveFailureReasons[code] ?? labels.shareSaveFailed;
}

/**
 * LC-115 R4: share-link card shared by the popup window and the in-page dialog.
 * Neither the share code nor the link is rendered anywhere (no text, tooltip,
 * or accessible label).
 */
// reuse-ignore: clipboard share card for popup and in-page dialog, unrelated to FolderPickerDialog
export function ClipboardShareCard({
  share,
  sessionId,
  port,
  listFolders,
  onClose,
  onOpenFolder,
  onViewFiles,
  titleId,
  draggable = false,
  pickerVariant,
  autoClose = false,
  closeDelayMs = 4_000,
}: ClipboardShareCardProps) {
  const [phase, setPhase] = useState<ShareCardPhase>("reading");
  const [shareTitle, setShareTitle] = useState<string | null>(null);
  const [itemCount, setItemCount] = useState<number | null>(null);
  const [sizeBytes, setSizeBytes] = useState<number | null>(null);
  const [needsPasscode, setNeedsPasscode] = useState(false);
  const [passcode, setPasscode] = useState("");
  const [passcodeError, setPasscodeError] = useState<string | null>(null);
  const [unavailableReason, setUnavailableReason] = useState<"expired" | "revoked" | "not_found" | null>(null);
  const [failureReason, setFailureReason] = useState<string | null>(null);
  const [viewError, setViewError] = useState<string | null>(null);
  const [savedResult, setSavedResult] = useState<ClipShareSaveResult | null>(null);
  const [target, setTarget] = useState<CloudTarget>({ id: null, name: PACK_FROM_SHARED_NAME });
  const [stayInShared, setStayInShared] = useState(true);
  const [choosingTarget, setChoosingTarget] = useState(false);
  const [viewBusy, setViewBusy] = useState(false);

  const mounted = useRef(true);
  const requestSeq = useRef(0);
  const requestId = useRef<string | null>(null);
  const passcodeInputRef = useRef<HTMLInputElement>(null);
  useEffect(() => {
    mounted.current = true;
    return () => { mounted.current = false; };
  }, []);

  const loadShare = useCallback(() => {
    const seq = ++requestSeq.current;
    requestId.current = null;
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
    setSavedResult(null);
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

  useEffect(() => {
    loadShare();
  }, [loadShare]);

  useEffect(() => {
    if (phase === "passcode") {
      passcodeInputRef.current?.focus();
    }
  }, [phase, passcodeError]);

  const dismiss = useCallback(() => {
    requestSeq.current += 1;
    onClose();
  }, [onClose]);

  const shownCountdown = useAutoCloseCountdown(phase === "saved" && autoClose, closeDelayMs, dismiss);

  const trimmedPasscode = passcode.trim();
  const passcodeMissing = needsPasscode && trimmedPasscode.length === 0;
  const saving = phase === "saving";

  const handleSave = useCallback(async () => {
    if (saving || viewBusy || passcodeMissing) return;
    const seq = ++requestSeq.current;
    requestId.current ??= newRequestId();
    setPhase("saving");
    setPasscodeError(null);
    setFailureReason(null);
    setViewError(null);
    try {
      const result = await port.saveShare({
        grantId: share.grantId,
        passcode: needsPasscode ? trimmedPasscode : undefined,
        targetFolderId: stayInShared ? null : target.id,
        stayInShared,
        requestId: requestId.current,
        expectedSessionId: sessionId,
      });
      if (!mounted.current || seq !== requestSeq.current) return;
      const failedCount = result.failedCount ?? 0;
      const unknownCount = result.unknownCount ?? 0;
      if (unknownCount > 0) {
        setSavedResult(result);
        setPhase("unknown");
        return;
      }
      if (failedCount > 0 && result.savedCount === 0) {
        requestId.current = null;
        setSavedResult(null);
        setFailureReason(saveFailureText(result.firstFailureCode ?? null));
        setPhase("failed");
        return;
      }
      if (failedCount > 0) {
        setSavedResult(result);
        setFailureReason(saveFailureText(result.firstFailureCode ?? null));
        setPhase("partial");
        return;
      }
      setSavedResult(result);
      setPhase("saved");
    } catch (error) {
      if (!mounted.current || seq !== requestSeq.current) return;
      const parsed = parsePortError(error, { code: "", messageKey: "" });
      if (parsed.retry === "reconcile") {
        setSavedResult(null);
        setPhase("unknown");
        return;
      }
      requestId.current = null;
      const refusal = passcodeRefusal(error);
      if (refusal) {
        setNeedsPasscode(true);
        setPasscodeError(refusal === "invalid" ? labels.sharePasscodeInvalid : labels.sharePasscodeRequired);
        setPhase("passcode");
        return;
      }
      const gone = shareUnavailableReason(error);
      if (gone) {
        setUnavailableReason(gone);
        setPhase("unavailable");
        return;
      }
      setFailureReason(saveFailureText(portErrorCode(error)));
      setPhase("failed");
    }
  }, [saving, viewBusy, passcodeMissing, port, share.grantId, needsPasscode, trimmedPasscode, stayInShared, target.id, sessionId]);

  const handleViewFiles = useCallback(async () => {
    if (saving || viewBusy || passcodeMissing) return;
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
  }, [saving, viewBusy, passcodeMissing, needsPasscode, port, share.grantId, trimmedPasscode, sessionId, onViewFiles]);

  const coverName = shareTitle || labels.shareDefaultName;
  const coverMeta =
    phase === "passcode"
      ? labels.sharePasscodeRequired
      : itemCount !== null
        ? formatShareMeta(itemCount, sizeBytes)
        : "";

  const landedName = savedResult?.landedFolder?.name ?? target.name;
  const landedId = savedResult?.landedFolder ? savedResult.landedFolder.id : target.id;
  const unknownFolderId = savedResult?.landedFolder?.id ?? null;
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
              ? labels.sharePartialSaved(savedResult?.savedCount ?? 0, savedResult?.failedCount ?? 0)
              : phase === "saved"
                ? savedResult?.moveFailed
                  ? labels.shareMoveFailed(landedName, target.name)
                  : labels.shareSavedAt(landedName)
                : labels.shareTitle;
  const subtitleText =
    phase === "unavailable" && unavailableReason
      ? unavailableReasonText(unavailableReason)
      : phase === "open_failed"
        ? failureReason ?? labels.shareOpenFailedFallback
        : viewError
          ? viewError
          : phase === "failed" || phase === "partial"
            ? failureReason ?? labels.shareSaveFailed
            : phase === "unknown"
              ? labels.shareUnknownHint(PACK_FROM_SHARED_NAME)
              : null;
  const subtitleTone =
    phase === "unavailable"
    || phase === "open_failed"
    || phase === "failed"
    || phase === "partial"
    || viewError !== null
      ? "error"
      : "default";
  const showFolderRow =
    phase === "reading" || phase === "passcode" || phase === "known" || phase === "saving" || phase === "failed";

  return (
    <>
      <div className="mp-clipboard-link-card" data-state={phase}>
        <ClipboardCardCover
          phase={phase === "saved" || phase === "partial" || phase === "unknown" ? "result" : phase === "saving" ? "submitting" : "confirm"}
          draggable={draggable}
          busyLabel={saving ? labels.shareSaving : null}
          onClose={saving ? undefined : dismiss}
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
            || phase === "saved"
            || viewError !== null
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
            onEnter={() => { void handleSave(); }}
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
        ) : phase === "saved" ? (
          <>
            <Button
              data-dialog-confirm
              variant="primary"
              className="mp-clipboard-share-open-folder"
              onClick={() => onOpenFolder(landedId, landedName)}
            >
              {labels.shareOpenFolder}
            </Button>
            <Button variant="ghost" className="mp-clip-popup-close" onClick={dismiss}>
              {autoClose ? labels.popupCloseCountdown(shownCountdown) : zhCN.common.close}
            </Button>
          </>
        ) : phase === "partial" || phase === "unknown" ? (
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
              pending={saving || viewBusy}
              onClick={() => {
                if (viewError) {
                  void handleViewFiles();
                } else {
                  void handleSave();
                }
              }}
            >
              {labels.popupRetry}
            </Button>
            <Button
              variant="secondary"
              className="mp-clipboard-share-view"
              pending={viewBusy}
              disabled={saving || viewBusy}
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
              pending={saving}
              disabled={saving || viewBusy || passcodeMissing || phase === "reading"}
              onClick={() => { void handleSave(); }}
            >
              {labels.shareSaveAction}
            </Button>
            <Button
              variant="secondary"
              className="mp-clipboard-share-view"
              pending={viewBusy}
              disabled={saving || viewBusy || passcodeMissing || phase === "reading"}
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
          canChoose={Boolean(listFolders) && !saving && !viewBusy}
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
