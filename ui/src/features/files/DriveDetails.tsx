import { useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { Button, Icon, InlineNotice, type BreadcrumbItem } from "../../components";
import { closeNativeDialogAnimated, openNativeDialogAnimated } from "../../components/motion";
import { formatByteSize } from "../../domain/format";
import { resolveMessage, zhCN } from "../../locales/zh-CN";
import { formatEntryModified } from "./format";
import type { DriveEntry, DriveEntryDetail, DrivePortError } from "./state/types";

export type DetailResult = { data: DriveEntryDetail } | { error: DrivePortError };

const twoDigits = (value: number) => String(value).padStart(2, "0");

export function formatDetailDateTime(iso: string | null | undefined): string | null {
  if (!iso) return null;
  const parsed = new Date(iso);
  if (Number.isNaN(parsed.getTime())) return null;
  const yyyy = String(parsed.getFullYear()).padStart(4, "0");
  const mm = twoDigits(parsed.getMonth() + 1);
  const dd = twoDigits(parsed.getDate());
  const hh = twoDigits(parsed.getHours());
  const min = twoDigits(parsed.getMinutes());
  return `${yyyy}-${mm}-${dd} ${hh}:${min}`;
}

function buildSubtitle(
  entry: DriveEntry,
  detail: DriveEntryDetail | null,
  loading: boolean,
  now: Date,
): string | null {
  if (entry.kind === "folder") {
    if (loading || !detail) return "统计中…";
    if (!detail.folderStats) return null;
    const { totalSizeBytes, fileCount, partial } = detail.folderStats;
    const sizeText = formatByteSize(totalSizeBytes, "file", "0 B");
    const countText = partial ? `${fileCount}+ 个文件` : `${fileCount} 个文件`;
    return partial ? `约 ${sizeText} • ${countText}` : `${sizeText} • ${countText}`;
  }
  const parts: string[] = [];
  if (entry.sizeBytes !== null) {
    parts.push(formatByteSize(entry.sizeBytes, "file", ""));
  }
  if (entry.modifiedAt !== null) {
    parts.push(formatEntryModified(entry, now));
  }
  return parts.length > 0 ? parts.join(" • ") : null;
}

function resolveLocationTarget(locationPath: BreadcrumbItem[]): { label: string; path: BreadcrumbItem[] } | null {
  if (locationPath.length === 0) return null;
  if (locationPath.length === 1) {
    return { label: "根目录", path: locationPath.slice(0, 1) };
  }
  const parent = locationPath[locationPath.length - 1]!;
  return {
    label: parent.name || "根目录",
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
  onNotify,
  now,
  close,
  retry,
  navigate,
}: {
  result: DetailResult | null;
  initialEntry?: DriveEntry | null;
  thumbnailUrl?: string | null;
  previewUrl?: string | null;
  onNotify?: (message: string, icon?: "check" | "alert") => void;
  now: () => Date;
  close: () => void;
  retry: () => void;
  navigate: (path: BreadcrumbItem[]) => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const closeButton = useRef<HTMLButtonElement>(null);
  const content = useRef<HTMLDivElement>(null);
  const outsidePointerDown = useRef(false);
  const closing = useRef(false);
  const restoreTarget = useRef<HTMLElement | null>(null);
  const [thumbFailed, setThumbFailed] = useState(false);
  const [localStatus, setLocalStatus] = useState<string | null>(null);

  useEffect(() => {
    const node = dialog.current;
    restoreTarget.current = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    openNativeDialogAnimated(node, closeButton.current);
    return () => {
      node?.close?.();
      if (restoreTarget.current?.isConnected) restoreTarget.current.focus({ preventScroll: true });
    };
  }, []);

  useEffect(() => {
    setThumbFailed(false);
  }, [thumbnailUrl, previewUrl]);

  const requestClose = () => {
    if (closing.current) return;
    closing.current = true;
    closeNativeDialogAnimated(dialog.current, restoreTarget.current, close);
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
      notify("已复制链接", "check");
    } catch {
      notify("复制失败", "alert");
    }
  };

  const data = result && "data" in result ? result.data : null;
  const displayEntry = data ?? initialEntry ?? null;
  const isError = Boolean(result && "error" in result);
  const loading = result === null;
  const subtitle = displayEntry ? buildSubtitle(displayEntry, data, loading, now()) : null;
  const locationTarget = data ? resolveLocationTarget(data.locationPath) : null;
  const createdText = data ? formatDetailDateTime(data.createdAt) : null;
  const modifiedText = data ? formatDetailDateTime(data.modifiedAt) : null;
  const addSource = data?.addSource?.trim() ? data.addSource.trim() : null;
  const sourceLink = data?.sourceLink?.trim() ? data.sourceLink.trim() : null;

  const activeMediaUrl = displayEntry?.kind === "folder" ? previewUrl : thumbnailUrl;

  return createPortal(
    <dialog
      ref={dialog}
      className="mp-dialog mp-dialog--details mp-glass"
      data-dialog="file-detail"
      aria-labelledby="drive-detail-title"
      onCancel={(event) => { event.preventDefault(); requestClose(); }}
      onKeyDown={(event) => { if (event.key === "Escape") { event.preventDefault(); requestClose(); } }}
      onPointerDown={(event) => {
        const rect = content.current?.getBoundingClientRect();
        outsidePointerDown.current = event.button === 0 && Boolean(rect) &&
          (event.clientX < rect!.left || event.clientX > rect!.right || event.clientY < rect!.top || event.clientY > rect!.bottom);
      }}
      onPointerUp={(event) => {
        const rect = content.current?.getBoundingClientRect();
        const outside = event.button === 0 && Boolean(rect) &&
          (event.clientX < rect!.left || event.clientX > rect!.right || event.clientY < rect!.top || event.clientY > rect!.bottom);
        if (outsidePointerDown.current && outside) requestClose();
        outsidePointerDown.current = false;
      }}
      onPointerCancel={() => { outsidePointerDown.current = false; }}
    >
      <div ref={content} className="mp-dialog-surface mp-detail-content">
        <header className="mp-dialog-header">
          <h2 id="drive-detail-title">{zhCN.files.details}</h2>
          <button ref={closeButton} type="button" aria-label="关闭详细信息" className="mp-detail-close" onClick={requestClose}>×</button>
        </header>
        <div className="mp-dialog-body">
          {!displayEntry && loading ? <p role="status">正在读取详细信息…</p> : null}
          {isError && result && "error" in result ? (
            <InlineNotice
              tone="error"
              message={resolveMessage(result.error.messageKey)}
              action={result.error.retry === "manual"
                ? <Button variant="secondary" size="sm" onClick={retry}>重试</Button>
                : undefined}
            />
          ) : null}
          {displayEntry ? (
            <div className="mp-detail-hero">
              <div className={`mp-detail-thumb mp-cat-${displayEntry.category}`} data-detail-kind={displayEntry.kind}>
                {displayEntry.kind === "folder" ? (
                  <div className="mp-detail-folder-art">
                    <Icon name="folder" size={44} />
                    {activeMediaUrl && !thumbFailed ? (
                      <img
                        className="mp-detail-folder-preview"
                        src={activeMediaUrl}
                        alt=""
                        onError={() => setThumbFailed(true)}
                      />
                    ) : null}
                  </div>
                ) : activeMediaUrl && !thumbFailed ? (
                  <img
                    className="mp-detail-thumb-img"
                    src={activeMediaUrl}
                    alt=""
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
          {data ? (
            <dl className="mp-detail-meta">
              {locationTarget ? (
                <>
                  <dt>文件位置</dt>
                  <dd>
                    <button
                      type="button"
                      className="mp-detail-link"
                      onClick={() => {
                        navigate(locationTarget.path);
                        requestClose();
                      }}
                    >
                      {locationTarget.label}
                    </button>
                  </dd>
                </>
              ) : null}
              {createdText ? (
                <>
                  <dt>创建时间</dt>
                  <dd>{createdText}</dd>
                </>
              ) : null}
              {modifiedText ? (
                <>
                  <dt>修改时间</dt>
                  <dd>{modifiedText}</dd>
                </>
              ) : null}
              {addSource ? (
                <>
                  <dt>添加来源</dt>
                  <dd>{addSource}</dd>
                </>
              ) : null}
              {sourceLink ? (
                <>
                  <dt>资源链接</dt>
                  <dd className="mp-detail-source-row">
                    {isNavigableLink(sourceLink) ? (
                      <a
                        className="mp-detail-source-link"
                        href={sourceLink}
                        target="_blank"
                        rel="noreferrer"
                        title={sourceLink}
                      >
                        {sourceLink}
                      </a>
                    ) : (
                      <span className="mp-detail-source-link" title={sourceLink}>{sourceLink}</span>
                    )}
                    <button
                      type="button"
                      className="mp-detail-copy-btn"
                      aria-label="复制链接"
                      onClick={() => void handleCopySourceLink(sourceLink)}
                    >
                      复制
                    </button>
                  </dd>
                </>
              ) : null}
            </dl>
          ) : null}
          {localStatus ? <p className="mp-detail-local-status" role="status">{localStatus}</p> : null}
        </div>
      </div>
    </dialog>,
    document.body,
  );
}
