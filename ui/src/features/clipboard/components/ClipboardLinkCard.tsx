import { useEffect, useState } from "react";
import { Icon, IconButton } from "../../../components";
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
import { ClipboardLinkText } from "./ClipboardLinkText";

const labels = zhCN.clipboard;

export type ClipboardCardPhase = "confirm" | "submitting" | "result";
export type ClipboardLinkState = "confirm" | "submitting" | "blocked" | "failed" | "added";

export interface ClipboardLinkCardProps {
  hit: ClipboardMagnetHit;
  phase: ClipboardCardPhase;
  admission: CloudAdmissionItem | null;
  failed: boolean;
  /** CLD-PV-2: the sanitized third-party preview (null until it lands, or off). */
  preview?: CloudLinkPreviewItem | null;
  /** CLD-PV-3: CLD-09 verdict; `limited`/`error` block the save (UIF-R34). */
  resourceStatus?: CloudResourceStatus;
  /** CLD-PV-7 (R9) amended by LNK-3: where the task landed. */
  target?: CloudTarget | null;
  /** LNK-3: the close button over the cover (close before the save; omitted while saving). */
  onClose?: () => void;
  closeLabel?: string;
  /** LNK-3/LNK-5: why a blocked/failed card cannot be saved. */
  failureReason?: string | null;
  /** Accessible name of the in-page dialog title. */
  titleId?: string;
  /** LNK-1: only the popup cover drags the frameless window. */
  draggable?: boolean;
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

function cardState(
  phase: ClipboardCardPhase,
  failed: boolean,
  blocked: boolean,
): ClipboardLinkState {
  if (phase === "submitting") return "submitting";
  if (phase === "result") return failed ? "failed" : "added";
  return blocked ? "blocked" : "confirm";
}

/**
 * LNK-3/LNK-5: the upper part shared by the in-page clipboard dialog and the
 * popup window: edge-to-edge cover with the close button, name and size over
 * it, then the title and subtitle block (blocked/failed reason or saved path).
 */
export function ClipboardLinkCard({
  hit,
  phase,
  admission,
  failed,
  preview = null,
  resourceStatus = "ok",
  target = null,
  onClose,
  closeLabel,
  failureReason = null,
  titleId,
  draggable = false,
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
  const confirmName = preview?.name ?? hit.displayName;
  const meta = phase === "confirm" ? previewMeta(preview) : "";
  const blocked = phase === "confirm" && (resourceStatus === "limited" || resourceStatus === "error");
  const blockedReason = resourceStatus === "limited"
    ? labels.resourceLimited
    : resourceStatus === "error"
      ? labels.resourceInvalid
      : null;
  const state = cardState(phase, failed, blocked);
  const title = state === "blocked"
    ? labels.blockedTitle
    : state === "failed"
      ? labels.failedTitle
      : state === "added"
        ? labels.addedTitle
        : labels.saveTitle;
  const arrival = state === "added" && target
    ? target.id === null ? labels.addedToDefault : labels.addedToFolder(target.name)
    : null;
  const subtitle = state === "blocked"
    ? blockedReason
    : state === "failed"
      ? (failureReason || labels.failedGeneric)
      : arrival;
  const subtitleTone = state === "blocked" || state === "failed" ? "error" : "default";

  return (
    <div className="mp-clipboard-link-card" data-state={state}>
      <div
        className="mp-clipboard-preview"
        data-phase={phase}
        data-thumbnail={thumbnail ? "true" : "false"}
        data-cover={coverUrl ? "true" : "false"}
        data-tauri-drag-region={draggable ? "deep" : undefined}
      >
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
              {/* A failed add has no size of its own; the link's display name already
                  carries its size hint, so no second, contradicting size is shown. */}
              {admission && (resultSize || !failed) ? (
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
        {onClose ? (
          <span className="mp-clipboard-close">
            <IconButton size="sm" appearance="overlay" label={closeLabel ?? zhCN.common.close} onClick={onClose}>
              <Icon name="x" size={14} />
            </IconButton>
          </span>
        ) : null}
      </div>
      <ClipboardLinkText
        title={title}
        subtitle={subtitle}
        tone={subtitleTone}
        titleId={titleId}
        announce={state !== "confirm" && state !== "submitting"}
      />
    </div>
  );
}
