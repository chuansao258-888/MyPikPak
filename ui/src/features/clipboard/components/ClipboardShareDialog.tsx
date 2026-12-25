import { useEffect, useRef, useState } from "react";
import { Button, Dialog, Icon } from "../../../components";
import { Truncate } from "../../../components/Truncate";
import { shareCodeFromMatchedUrl, shareHitLabel, type ClipboardShareHit } from "../../../domain/clipboard";
import { zhCN } from "../../../locales/zh-CN";

const labels = zhCN.clipboard;

/** CLIP-3d: the read-only preview result, declared structurally so the
 *  clipboard feature keeps its isolation edge (FE-AC-09). */
export type SharePreviewOutcome =
  | { status: "ok"; snapshot: { titleLabel: string | null; items: unknown[] } }
  | { status: "passcode_required" }
  | { status: "unavailable"; reason: "expired" | "revoked" | "not_found" };

/** CLIP-3d: the read-only preview surface; structurally `SharePort.resolve`. */
export interface ShareResolvePort {
  resolve?(input: {
    shareCode: string;
    passcode?: string | null;
    expectedSessionId: string;
  }): Promise<SharePreviewOutcome>;
}

export interface ClipboardShareDialogProps {
  hit: ClipboardShareHit;
  sessionId: string;
  resolve?: ShareResolvePort;
  /** CLIP-3d: 「转存到云盘」enters the existing prefilled 查看分享码 flow. */
  onTransfer: () => void;
  onClose: () => void;
  originElement?: HTMLElement | null;
}

interface Preview {
  title: string | null;
  fileCount: number | null;
  needsPasscode: boolean;
}

/**
 * CLIP-3d: the share-link modal. It opens straight away and reads the share
 * read-only for its preview card while the user decides; a share that needs an
 * extraction code simply keeps the detected URL as the card label.
 */
export function ClipboardShareDialog({
  hit, sessionId, resolve, onTransfer, onClose, originElement,
}: ClipboardShareDialogProps) {
  const [preview, setPreview] = useState<Preview | null>(null);
  const [loading, setLoading] = useState(false);
  const scope = useRef(0);

  useEffect(() => {
    const code = shareCodeFromMatchedUrl(hit.url);
    setPreview(null);
    // Only a link with no passcode requirement can be previewed silently; a
    // passcode stays masked (CLIP-1d) and the transfer step asks for it.
    if (!code || !resolve?.resolve || hit.passcode) {
      setLoading(false);
      return;
    }
    const token = ++scope.current;
    setLoading(true);
    resolve.resolve({ shareCode: code, expectedSessionId: sessionId }).then((outcome) => {
      if (token !== scope.current) return;
      setLoading(false);
      if (outcome.status === "ok") {
        setPreview({
          title: outcome.snapshot.titleLabel ?? null,
          fileCount: outcome.snapshot.items.length,
          needsPasscode: false,
        });
      } else if (outcome.status === "passcode_required") {
        setPreview({ title: null, fileCount: null, needsPasscode: true });
      } else {
        setPreview(null);
      }
    }, () => {
      if (token !== scope.current) return;
      setLoading(false);
    });
    return () => { scope.current += 1; };
  }, [hit.url, hit.passcode, sessionId, resolve]);

  const title = preview?.title ?? shareHitLabel(hit, labels.passcodeBadge);

  return (
    <Dialog
      open
      labelledBy="mp-clipboard-share-title"
      className="mp-clipboard-dialog mp-clipboard-share-dialog"
      originElement={originElement ?? null}
      onClose={onClose}
    >
      <header className="mp-clipboard-dialog-head">
        <strong id="mp-clipboard-share-title">{labels.shareTitle}</strong>
        <span className="mp-clipboard-dialog-badge" data-tone="share">{labels.shareBadge}</span>
        {hit.passcode ? (
          <span className="mp-clipboard-dialog-badge" data-tone="passcode">{labels.passcodeBadge}</span>
        ) : null}
      </header>

      <div className="mp-clipboard-preview" data-phase="confirm" data-thumbnail="false">
        <span className="mp-clipboard-preview-glyph" aria-hidden="true">
          <Icon name="link" size={40} />
        </span>
        <div className="mp-clipboard-preview-veil">
          <Truncate text={title} title={hit.url} className="mp-clipboard-preview-name" />
          <span className="mp-clipboard-preview-meta">
            {loading
              ? labels.previewLoading
              : preview?.fileCount != null
                ? labels.fileCount(preview.fileCount)
                : preview?.needsPasscode
                  ? labels.passcodePending
                  : hit.url.replace(/^https:\/\//, "")}
          </span>
        </div>
      </div>

      <div className="mp-clipboard-dialog-actions">
        <Button data-dialog-confirm variant="primary" className="mp-clipboard-share-transfer" onClick={onTransfer}>
          {labels.transfer}
        </Button>
        <Button variant="ghost" className="mp-clipboard-share-ignore" onClick={onClose}>
          {labels.ignore}
        </Button>
      </div>
    </Dialog>
  );
}
