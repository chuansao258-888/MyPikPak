import { useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { Button, Icon, IconButton, InlineNotice, type BreadcrumbItem } from "../../components";
import { closeNativeDialogAnimated, openNativeDialogAnimated } from "../../components/motion";
import { formatByteSize, formatDetailTime, formatListTime } from "../../domain/format";
import { resolveMessage, zhCN } from "../../locales/zh-CN";
import type { DriveEntry, DriveEntryDetail, DrivePortError } from "./state/types";

export type DetailResult = { data: DriveEntryDetail } | { error: DrivePortError };

function buildSubtitle(
  entry: DriveEntry,
  detail: DriveEntryDetail | null,
  loading: boolean,
  now: Date,
): string | null {
  if (entry.kind === "folder") {
    if (loading || !detail) return "统计中…";
    if (!detail.folderStats) return null;
    const { folderCount, fileCount, partial } = detail.folderStats;
    const count = folderCount + fileCount;
    return `${partial ? "约 " : ""}${count}${partial ? "+" : ""} 个项目`;
  }
  // UI-R70d: the file subtitle is permanent (size • time) so the hero keeps one
  // height across loading and loaded; the values come from the local entry first.
  const parts: string[] = [];
  if (entry.sizeBytes !== null) parts.push(formatByteSize(entry.sizeBytes, "file", ""));
  if (entry.modifiedAt !== null) parts.push(formatListTime(Date.parse(entry.modifiedAt), now.getTime()));
  return parts.length > 0 ? parts.join(" • ") : null;
}

function DetailSkeleton({ width }: { width: number }) {
  return <span className="mp-detail-skeleton" style={{ width }} aria-hidden="true" />;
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
  const content = useRef<HTMLDivElement>(null);
  const outsidePointerDown = useRef(false);
  const closing = useRef(false);
  const restoreTarget = useRef<HTMLElement | null>(null);
  const [thumbFailed, setThumbFailed] = useState(false);
  const [thumbLoaded, setThumbLoaded] = useState(false);
  const [localStatus, setLocalStatus] = useState<string | null>(null);

  useEffect(() => {
    const node = dialog.current;
    // A Suspense hide/reveal reconnects this effect without unmounting. If an exit is
    // already running, reopening would cancel it before `close` clears the parent state.
    if (!closing.current) {
      restoreTarget.current = document.activeElement instanceof HTMLElement ? document.activeElement : null;
      openNativeDialogAnimated(node, node?.querySelector(".mp-detail-close") ?? null);
    }
    return () => {
      if (!closing.current) node?.close?.();
      if (restoreTarget.current?.isConnected) restoreTarget.current.focus({ preventScroll: true });
    };
  }, []);

  useEffect(() => {
    if (!closing.current || result !== null) return;
    closing.current = false;
    openNativeDialogAnimated(dialog.current, dialog.current?.querySelector(".mp-detail-close") ?? null);
  }, [result]);

  useEffect(() => {
    setThumbFailed(false);
    setThumbLoaded(false);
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
  const createdText = data?.createdAt ? formatDetailTime(Date.parse(data.createdAt)) : null;
  const modifiedText = displayEntry?.modifiedAt ? formatDetailTime(Date.parse(displayEntry.modifiedAt)) : "—";
  const addSource = data?.addSource?.trim() ? data.addSource.trim() : null;
  const sourceLink = data?.sourceLink?.trim() ? data.sourceLink.trim() : null;
  const folderStats = data?.folderStats ?? null;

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
          <IconButton label="关闭" className="mp-detail-close" onClick={requestClose}>×</IconButton>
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
                        className={`mp-detail-folder-preview${thumbLoaded ? " mp-thumb-fade-in" : ""}`}
                        src={activeMediaUrl}
                        alt=""
                        onLoad={() => setThumbLoaded(true)}
                        onError={() => setThumbFailed(true)}
                      />
                    ) : null}
                  </div>
                ) : activeMediaUrl && !thumbFailed ? (
                  <img
                    className={`mp-detail-thumb-img${thumbLoaded ? " mp-thumb-fade-in" : ""}`}
                    src={activeMediaUrl}
                    alt=""
                    onLoad={() => setThumbLoaded(true)}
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
              <dt>文件位置</dt>
              <dd>
                {locationTarget ? (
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
                ) : loading ? (
                  <DetailSkeleton width={96} />
                ) : (
                  "—"
                )}
              </dd>
              <dt>类型</dt>
              <dd>{displayEntry.kind === "folder" ? "文件夹" : "文件"}</dd>
              <dt>大小</dt>
              <dd>
                {displayEntry.kind === "folder"
                  ? (!data
                      ? "统计中…"
                      : folderStats
                        ? `${folderStats.partial ? "约 " : ""}${formatByteSize(folderStats.totalSizeBytes, "file", zhCN.unknownMeta)}`
                        : zhCN.unknownMeta)
                  : formatByteSize(displayEntry.sizeBytes, "file", zhCN.unknownMeta)}
              </dd>
              <dt>创建时间</dt>
              <dd>{createdText ?? (loading ? <DetailSkeleton width={120} /> : "—")}</dd>
              <dt>修改时间</dt>
              <dd>{modifiedText}</dd>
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
