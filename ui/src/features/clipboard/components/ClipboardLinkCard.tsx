import { useEffect, useState } from "react";
import { Icon } from "../../../components";
import { isReducedMotionActive } from "../../../components/motion";
import { Thumb } from "../../../components/Thumb";
import { Truncate } from "../../../components/Truncate";
import { formatByteSize } from "../../../domain/format";
import type {
  CloudAdmissionItem,
  CloudLinkPreviewItem,
  CloudResourceStatus,
  CloudTarget,
} from "../../../domain/cloud";
import type { ClipboardMagnetHit } from "../../../domain/clipboard";
import { zhCN } from "../../../locales/zh-CN";

const labels = zhCN.clipboard;

export type ClipboardCardPhase = "confirm" | "submitting" | "result";

export interface ClipboardLinkCardProps {
  hit: ClipboardMagnetHit;
  phase: ClipboardCardPhase;
  admission: CloudAdmissionItem | null;
  failed: boolean;
  /** L07: the popup title bar already carries the state, so its success card drops
   *  the duplicate headline; an empty string hides the heading. */
  title?: string;
  /** CLD-PV-2: the sanitized third-party preview (null until it lands, or off). */
  preview?: CloudLinkPreviewItem | null;
  /** CLD-PV-3: CLD-09 verdict; `limited`/`error` disable the add buttons. */
  resourceStatus?: CloudResourceStatus;
  /** CLD-PV-7 (R9): where the task landed; `id:null` means the default folder. */
  target?: CloudTarget | null;
}

/** Stable short form of the 40-char fingerprint, for the badge only. */
export function shortFingerprint(fingerprint: string): string {
  return fingerprint.slice(0, 8);
}

function previewMeta(preview: CloudLinkPreviewItem | null | undefined): string {
  if (!preview) return "";
  return [
    preview.size !== null
      ? formatByteSize(preview.size, "file", labels.unknownSize, { compact: true })
      : null,
    preview.fileCount !== null && (preview.isFolder || preview.fileCount > 1)
      ? labels.fileCount(preview.fileCount)
      : null,
  ]
    .filter((part): part is string => part !== null)
    .join(" · ");
}

/**
 * CLD-POP-3 (R-CLD1): the content shared by the in-page clipboard dialog and
 * the independent popup window — the detected-link header plus the preview
 * card that flips to the SpeedSave result card after a submit.
 */
export function ClipboardLinkCard({
  hit,
  phase,
  admission,
  failed,
  title,
  preview,
  resourceStatus = "ok",
  target = null,
}: ClipboardLinkCardProps) {
  const thumbnail = admission?.thumbnailPreviewUrl ?? null;
  const resultName = admission?.fileName ?? hit.displayName;
  const resultSize = admission?.fileSize ?? null;
  const [brokenCover, setBrokenCover] = useState<string | null>(null);
  const reducedMotion = isReducedMotionActive();
  const coverUrl =
    preview?.coverDataUrl && preview.coverDataUrl !== brokenCover
      ? preview.coverDataUrl
      : null;
  useEffect(() => setBrokenCover(null), [preview?.coverDataUrl]);

  const badge = failed
    ? labels.failedBadge
    : admission?.outcome === "confirmed"
      ? labels.addedBadge
      : labels.unknownBadge;
  const linkType = labels.linkType(hit.kind);
  const heading = title !== undefined
    ? title
    : hit.kind === "magnet" ? labels.magnetTitle : labels.detectedLinkTitle(linkType);
  const confirmName = preview?.name ?? hit.displayName;
  const meta = phase === "confirm" ? previewMeta(preview) : "";
  const blocked = phase === "confirm" && (resourceStatus === "limited" || resourceStatus === "error");
  const blockedReason = resourceStatus === "limited"
    ? labels.resourceLimited
    : resourceStatus === "error"
      ? labels.resourceInvalid
      : null;
  const arrival = phase === "result" && !failed && target
    ? target.id === null ? labels.addedToDefault : labels.addedToFolder(target.name)
    : null;

  return (
    <>
      <header className="mp-clipboard-dialog-head" data-headless={heading ? undefined : "true"}>
        {heading ? <strong id="mp-clipboard-magnet-title">{heading}</strong> : null}
        <span className="mp-clipboard-dialog-badge" data-tone={hit.kind}>{linkType}</span>
      </header>

      <div className="mp-clipboard-preview" data-phase={phase}
        data-thumbnail={thumbnail ? "true" : "false"} data-cover={coverUrl ? "true" : "false"}>
        {phase === "confirm" && coverUrl ? (
          <Thumb className="mp-clipboard-preview-image" src={coverUrl} fade={false} loading="eager"
            onError={() => setBrokenCover(coverUrl)} />
        ) : thumbnail && phase !== "confirm" ? (
          <img className="mp-clipboard-preview-ambient" src={thumbnail} alt="" aria-hidden="true" />
        ) : null}
        {phase === "confirm" ? (
          coverUrl ? null : (
            <span className="mp-clipboard-preview-glyph" aria-hidden="true"
              style={reducedMotion ? { transition: "none", transform: "none" } : undefined}>
              <Icon name="download" size={40} />
            </span>
          )
        ) : thumbnail ? (
          <Thumb className="mp-clipboard-preview-image" src={thumbnail} fade={false} loading="eager" />
        ) : (
          <span className="mp-clipboard-preview-glyph" aria-hidden="true"
            style={reducedMotion ? { transition: "none", transform: "none" } : undefined}>
            <Icon name="download" size={40} />
          </span>
        )}
        <div className="mp-clipboard-preview-veil">
          {phase === "confirm" ? (
            <>
              <Truncate text={confirmName} className="mp-clipboard-preview-name" />
              {meta ? (
                <span className="mp-clipboard-preview-meta">{meta}</span>
              ) : hit.kind === "magnet" ? (
                <span className="mp-clipboard-preview-meta">
                  {labels.fingerprint}
                  <code>{shortFingerprint(hit.fingerprint)}</code>
                </span>
              ) : null}
            </>
          ) : (
            <>
              <span className="mp-clipboard-preview-icon" aria-hidden="true">
                <Icon name="doc" size={16} />
              </span>
              <Truncate text={resultName} className="mp-clipboard-preview-name" />
              {/* Without an admission (add failed) the link's own display name already
                  carries its size hint, so no second, contradicting size is shown. */}
              {admission ? (
                <span className="mp-clipboard-preview-meta">
                  {/* L26: the confirm hint prints the ed2k size with one decimal, so the
                      result card uses the same shared compact precision. */}
                  {resultSize
                    ? formatByteSize(resultSize, "file", labels.unknownSize, { compact: true })
                    : labels.unknownSize}
                </span>
              ) : null}
              <span className="mp-clipboard-preview-status" data-failed={failed ? "true" : "false"}>
                {badge}
              </span>
            </>
          )}
        </div>
        {phase === "submitting" ? (
          <span className="mp-clipboard-preview-busy">{labels.submitting}</span>
        ) : null}
      </div>
      {arrival ? (
        <p className="mp-clipboard-preview-arrival" role="status">{arrival}</p>
      ) : null}
      {blocked && blockedReason ? (
        <p className="mp-clipboard-preview-blocked" role="alert">{blockedReason}</p>
      ) : null}
    </>
  );
}