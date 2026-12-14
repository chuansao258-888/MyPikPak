import { Icon } from "../../../components";
import { formatByteSize } from "../../../domain/format";
import type { CloudAdmissionItem } from "../../../domain/cloud";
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
}

/** Stable short form of the 40-char fingerprint, for the badge only. */
export function shortFingerprint(fingerprint: string): string {
  return fingerprint.slice(0, 8);
}

/**
 * CLD-POP-3 (R-CLD1): the content shared by the in-page clipboard dialog and
 * the independent popup window — the detected-link header plus the preview
 * card that flips to the SpeedSave result card after a submit.
 */
export function ClipboardLinkCard({ hit, phase, admission, failed, title }: ClipboardLinkCardProps) {
  const thumbnail = admission?.thumbnailPreviewUrl ?? null;
  const resultName = admission?.fileName ?? hit.displayName;
  const resultSize = admission?.fileSize ?? null;
  const badge = failed
    ? labels.failedBadge
    : admission?.outcome === "confirmed"
      ? labels.addedBadge
      : labels.unknownBadge;
  const linkType = labels.linkType(hit.kind);
  const heading = title !== undefined
    ? title
    : hit.kind === "magnet" ? labels.magnetTitle : labels.detectedLinkTitle(linkType);

  return (
    <>
      <header className="mp-clipboard-dialog-head" data-headless={heading ? undefined : "true"}>
        {heading ? <strong id="mp-clipboard-magnet-title">{heading}</strong> : null}
        <span className="mp-clipboard-dialog-badge" data-tone={hit.kind}>{linkType}</span>
      </header>

      <div className="mp-clipboard-preview" data-phase={phase} data-thumbnail={thumbnail ? "true" : "false"}>
        {thumbnail ? (
          <img className="mp-clipboard-preview-ambient" src={thumbnail} alt="" aria-hidden="true" />
        ) : null}
        {thumbnail && phase !== "confirm" ? (
          <img className="mp-clipboard-preview-image" src={thumbnail} alt="" />
        ) : (
          <span className="mp-clipboard-preview-glyph" aria-hidden="true">
            <Icon name="download" size={40} />
          </span>
        )}
        <div className="mp-clipboard-preview-veil">
          {phase === "confirm" ? (
            <>
              <span className="mp-clipboard-preview-name" title={hit.displayName}>{hit.displayName}</span>
              {hit.kind === "magnet" ? (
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
              <span className="mp-clipboard-preview-name" title={resultName}>{resultName}</span>
              <span className="mp-clipboard-preview-meta">
                {/* L26: the confirm hint prints the ed2k size with one decimal, so the
                    result card uses the same shared compact precision. */}
                {resultSize
                  ? formatByteSize(resultSize, "file", labels.unknownSize, { compact: true })
                  : labels.unknownSize}
              </span>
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
    </>
  );
}
