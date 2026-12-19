import { useEffect, useState } from "react";
import { ActionButton, Button, Dialog, Icon, InlineNotice, type BreadcrumbItem } from "../../components";
import { Thumb } from "../../components/Thumb";
import { formatByteSize, formatDetailTime } from "../../domain/format";
import { resolveMessage, zhCN } from "../../locales/zh-CN";
import type { DriveEntry, DriveEntryDetail, DrivePortError } from "./state/types";

export type DetailResult = { data: DriveEntryDetail } | { error: DrivePortError };

function buildSubtitle(
  entry: DriveEntry,
  detail: DriveEntryDetail | null,
  loading: boolean,
): string | null {
  if (entry.kind !== "folder") return null;
  if (loading || !detail) return zhCN.files.detailsStatsPending;
  if (!detail.folderStats) return null;
  const { folderCount, fileCount, partial } = detail.folderStats;
  const count = folderCount + fileCount;
  return partial ? zhCN.files.detailsPartialCount(count) : zhCN.files.itemCountText(count);
}

function DetailSkeleton({ width }: { width: number }) {
  return <span className="mp-detail-skeleton" style={{ width }} aria-hidden="true" />;
}

function resolveLocationTarget(locationPath: BreadcrumbItem[]): { label: string; path: BreadcrumbItem[] } | null {
  if (locationPath.length === 0) return null;
  if (locationPath.length === 1) {
    return { label: zhCN.files.detailsRoot, path: locationPath.slice(0, 1) };
  }
  const parent = locationPath[locationPath.length - 1]!;
  return {
    label: parent.name || zhCN.files.detailsRoot,
    path: locationPath,
  };
}

function isNavigableLink(url: string): boolean {
  return /^https?:\/\//i.test(url) || /^magnet:/i.test(url);
}

export function DriveDetails({
  result,
  initialEntry,
  thumbnailUrl,
  previewUrl,
  thumbnailCached = false,
  onNotify,
  close,
  retry,
  navigate,
}: {
  result: DetailResult | null;
  initialEntry?: DriveEntry | null;
  thumbnailUrl?: string | null;
  previewUrl?: string | null;
  thumbnailCached?: boolean;
  onNotify?: (message: string, icon?: "check" | "alert") => void;
  close: () => void;
  retry: () => void;
  navigate: (path: BreadcrumbItem[]) => void;
}) {
  const [thumbFailed, setThumbFailed] = useState(false);
  const [localStatus, setLocalStatus] = useState<string | null>(null);

  useEffect(() => {
    setThumbFailed(false);
  }, [thumbnailUrl, previewUrl]);

  useEffect(() => {
    const panel = document.querySelector<HTMLElement>('[data-dialog="file-detail"]');
    if (panel && !panel.contains(document.activeElement)) panel.focus({ preventScroll: true });
  }, [result]);

  const requestClose = () => {
    close();
  };

  const notify = (message: string, icon: "check" | "alert") => {
    onNotify?.(message, icon);
    if (!onNotify) {
      setLocalStatus(message);
    }
  };

  const handleCopySourceLink = async (link: string) => {
    try {
      if (!navigator.clipboard?.writeText) {
        throw new Error("clipboard unavailable");
      }
      await navigator.clipboard.writeText(link);
      notify(zhCN.files.detailsCopySuccess, "check");
    } catch {
      notify(zhCN.files.detailsCopyFailed, "alert");
    }
  };

  const data = result && "data" in result ? result.data : null;
  const displayEntry = data ?? initialEntry ?? null;
  const isError = Boolean(result && "error" in result);
  const loading = result === null;
  const subtitle = displayEntry ? buildSubtitle(displayEntry, data, loading) : null;
  const locationTarget = data ? resolveLocationTarget(data.locationPath) : null;
  const createdText = data?.createdAt ? formatDetailTime(Date.parse(data.createdAt)) : null;
  const modifiedText = displayEntry?.modifiedAt ? formatDetailTime(Date.parse(displayEntry.modifiedAt)) : "—";
  const addSource = data?.addSource?.trim() ? data.addSource.trim() : null;
  const sourceLink = data?.sourceLink?.trim() ? data.sourceLink.trim() : null;
  const folderStats = data?.folderStats ?? null;

  const activeMediaUrl = displayEntry?.kind === "folder" ? previewUrl : thumbnailUrl;
  const fileThumb = displayEntry?.kind === "file" && Boolean(activeMediaUrl) && !thumbFailed;

  return (
    <Dialog
      open
      labelledBy="drive-detail-title"
      closeLabel={zhCN.common.close}
      className="mp-dialog mp-dialog--details"
      surfaceClassName="mp-detail-content"
      panelData={{ "data-dialog": "file-detail" }}
      title={<h2 id="drive-detail-title">{zhCN.files.details}</h2>}
      onClose={requestClose}
    >
      <div className="mp-dialog-body">
        {!displayEntry && loading ? <p role="status">{zhCN.files.detailsLoading}</p> : null}
        {isError && result && "error" in result ? (
          <InlineNotice
            tone="error"
            message={resolveMessage(result.error.messageKey)}
            action={result.error.retry === "manual"
              ? <Button variant="secondary" size="sm" onClick={retry}>{zhCN.files.retryLoad}</Button>
              : undefined}
          />
        ) : null}
        {displayEntry ? (
          <div className="mp-detail-hero">
            <div className={`mp-detail-thumb ${fileThumb ? "mp-detail-thumb--media" : "mp-detail-thumb--icon"} mp-cat-${displayEntry.category}`} data-detail-kind={displayEntry.kind}>
              {displayEntry.kind === "folder" ? (
                <div className="mp-detail-folder-art">
                  <Icon name="folder" size={44} />
                  {activeMediaUrl && !thumbFailed ? (
                    <Thumb
                      className="mp-detail-folder-preview"
                      src={activeMediaUrl}
                      fade={!thumbnailCached}
                      loading="eager"
                      onError={() => setThumbFailed(true)}
                    />
                  ) : null}
                </div>
              ) : activeMediaUrl && !thumbFailed ? (
                <Thumb
                  className="mp-detail-thumb-img"
                  src={activeMediaUrl}
                  fade={!thumbnailCached}
                  loading="eager"
                  onError={() => setThumbFailed(true)}
                />
              ) : (
                <Icon name={displayEntry.category} size={44} />
              )}
            </div>
            <h3 className="mp-detail-name">{displayEntry.name}</h3>
            {subtitle ? (
              <p className="mp-detail-subtitle" role={loading && displayEntry.kind === "folder" ? "status" : undefined}>
                {subtitle}
              </p>
            ) : null}
          </div>
        ) : null}
        {displayEntry ? (
          <dl className="mp-detail-meta">
            <dt>{zhCN.files.detailsLocation}</dt>
            <dd>
              {locationTarget ? (
                <ActionButton intent="link"
                  className="mp-detail-link"
                  onClick={() => {
                    navigate(locationTarget.path);
                    requestClose();
                  }}
                >
                  {locationTarget.label}
                </ActionButton>
              ) : loading ? (
                <DetailSkeleton width={96} />
              ) : (
                "—"
              )}
            </dd>
            <dt>{zhCN.files.detailsKind}</dt>
            <dd>{displayEntry.kind === "folder" ? zhCN.folderKindLabel : zhCN.files.detailsKindFile}</dd>
            <dt>{zhCN.files.detailsSize}</dt>
            <dd>
              {displayEntry.kind === "folder"
                ? (!data
                    ? zhCN.files.detailsStatsPending
                    : folderStats
                      ? (folderStats.partial
                          ? zhCN.files.detailsApproxSize(formatByteSize(folderStats.totalSizeBytes, "file", zhCN.unknownMeta))
                          : formatByteSize(folderStats.totalSizeBytes, "file", zhCN.unknownMeta))
                      : zhCN.unknownMeta)
                : formatByteSize(displayEntry.sizeBytes, "file", zhCN.unknownMeta)}
            </dd>
            <dt>{zhCN.files.detailsCreated}</dt>
            <dd>{createdText ?? (loading ? <DetailSkeleton width={120} /> : "—")}</dd>
            <dt>{zhCN.files.detailsModified}</dt>
            <dd>{modifiedText}</dd>
            {addSource ? (
              <>
                <dt>{zhCN.files.detailsAddSource}</dt>
                <dd>{addSource}</dd>
              </>
            ) : null}
            {sourceLink ? (
              <>
                <dt>{zhCN.files.detailsSourceLink}</dt>
                <dd className="mp-detail-source-row">
                  {isNavigableLink(sourceLink) ? (
                    <a
                      className="mp-detail-source-link mp-text-truncate"
                      href={sourceLink}
                      target="_blank"
                      rel="noreferrer"
                      title={sourceLink}
                    >
                      {sourceLink}
                    </a>
                  ) : (
                    <span className="mp-detail-source-link mp-text-truncate" title={sourceLink}>{sourceLink}</span>
                  )}
                  <ActionButton intent="link"
                    className="mp-detail-copy-btn"
                    aria-label={zhCN.files.detailsCopyLink}
                    onClick={() => void handleCopySourceLink(sourceLink)}
                  >
                    {zhCN.files.detailsCopy}
                  </ActionButton>
                </dd>
              </>
            ) : null}
          </dl>
        ) : null}
        {localStatus ? <p className="mp-detail-local-status" role="status">{localStatus}</p> : null}
      </div>
    </Dialog>
  );
}
