import { useEffect, useRef } from "react";
import { createPortal } from "react-dom";
import { Button, InlineNotice, type BreadcrumbItem } from "../../components";
import { closeNativeDialogAnimated, openNativeDialogAnimated } from "../../components/motion";
import { resolveMessage, zhCN } from "../../locales/zh-CN";
import { formatEntryModified, formatEntrySize } from "./format";
import type { DriveEntryDetail, DrivePortError } from "./state/types";

export type DetailResult = { data: DriveEntryDetail } | { error: DrivePortError };

export function DriveDetails({ result, now, close, retry, navigate }: {
  result: DetailResult | null;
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
  useEffect(() => {
    const node = dialog.current;
    restoreTarget.current = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    openNativeDialogAnimated(node, closeButton.current);
    return () => {
      node?.close?.();
      if (restoreTarget.current?.isConnected) restoreTarget.current.focus({ preventScroll: true });
    };
  }, []);
  const requestClose = () => {
    if (closing.current) return;
    closing.current = true;
    closeNativeDialogAnimated(dialog.current, restoreTarget.current, close);
  };
  const data = result && "data" in result ? result.data : null;
  return createPortal(
    <dialog ref={dialog} className="mp-dialog mp-glass" data-dialog="file-detail"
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
      onPointerCancel={() => { outsidePointerDown.current = false; }}>
      <div ref={content} className="mp-dialog-surface mp-detail-content">
        <header className="mp-dialog-header">
          <h2 id="drive-detail-title">{zhCN.files.details}</h2>
          <button ref={closeButton} type="button" aria-label="关闭详细信息" className="mp-detail-close" onClick={requestClose}>×</button>
        </header>
        <div className="mp-dialog-body">
          {!result ? <p role="status">正在读取详细信息…</p> : null}
          {result && "error" in result ? <InlineNotice tone="error" message={resolveMessage(result.error.messageKey)}
            action={result.error.retry === "manual"
              ? <Button variant="secondary" size="sm" onClick={retry}>重试</Button> : undefined} /> : null}
          {data ? <dl>
            <dt>名称</dt><dd>{data.name}</dd>
            <dt>位置</dt><dd className="mp-detail-path">{data.locationPath.map((crumb, index) => (
              <button key={crumb.id ?? "root"} type="button" className="mp-crumb-btn"
                onClick={() => navigate(data.locationPath.slice(0, index + 1))}>{crumb.name}</button>
            ))}</dd>
            <dt>大小</dt><dd>{formatEntrySize(data)}</dd>
            <dt>修改时间</dt><dd>{formatEntryModified(data, now())}</dd>
            <dt>创建时间</dt><dd>{formatEntryModified({ ...data, modifiedAt: data.createdAt }, now())}</dd>
            {data.kind === "folder" ? <>
              <dt>包含</dt><dd>{data.folderStats ? `${data.folderStats.folderCount} 个文件夹 · ${data.folderStats.fileCount} 个文件` : zhCN.unknownMeta}</dd>
            </> : null}
          </dl> : null}
        </div>
      </div>
    </dialog>, document.body,
  );
}
