import { useCallback, useEffect, useRef, type KeyboardEvent, type ReactNode } from "react";
import { Button, Dialog, Icon } from "..";
import type { SharedDriveEntry as DriveEntry } from "../SharedDriveEntry";
import { formatByteSize } from "../../domain/format";
import { useImportBrowser, type ImportFolder, type ImportRow } from "./useImportBrowser";
import "./collection-import.css";

export interface CollectionImportDialogProps {
  open: boolean;
  collectionName: string;
  browser: ReturnType<typeof useImportBrowser>;
  originElement?: HTMLElement | null;
  pending?: boolean;
  error?: string;
  onClose: () => void;
  onConfirm: () => void;
  title?: string;
  foldersOnly?: boolean;
  footer?: ReactNode;
}

function EntryIcon({ entry, size = 20 }: { entry: DriveEntry; size?: number }) {
  const name = entry.kind === "folder" ? "folder" : entry.category;
  return <Icon name={name === "folder" ? "folder" : name === "video" || name === "image" || name === "audio" || name === "doc" || name === "archive" ? name : "other"} size={size} />;
}

export function CollectionImportDialog({ open, collectionName, browser, originElement, pending = false, error = "", onClose, onConfirm, title, foldersOnly = false, footer }: CollectionImportDialogProps) {
  const listRef = useRef<HTMLDivElement>(null);
  const searchInputRef = useRef<HTMLInputElement>(null);
  const rowRefs = useRef(new Map<string, HTMLDivElement>());
  const focusRow = useCallback((id: string | null) => {
    const canOpen = (row: ImportRow) => !row.member || row.kind === "folder";
    const target = (id && browser.rows.find((row) => row.id === id && canOpen(row)) ? rowRefs.current.get(id) : null)
      || rowRefs.current.get(browser.rows.find(canOpen)?.id ?? "");
    if (target) target.focus({ preventScroll: true }); else listRef.current?.focus({ preventScroll: true });
  }, [browser.rows]);

  useEffect(() => {
    if (!open || browser.loadStatus !== "ready") return;
    const canOpen = (row: ImportRow) => !row.member || row.kind === "folder";
    const targetId = browser.rows.some((row) => row.id === browser.focusId && canOpen(row))
      ? browser.focusId : browser.rows.find(canOpen)?.id ?? null;
    if (targetId !== browser.focusId) browser.setFocusId(targetId);
    if (document.activeElement === searchInputRef.current) return;
    requestAnimationFrame(() => {
      if (document.activeElement !== searchInputRef.current) focusRow(targetId);
    });
  }, [open, browser.scopeKey, browser.rows, browser.loadStatus, browser.focusId, browser.setFocusId, focusRow]);

  useEffect(() => {
    const list = listRef.current;
    if (!open || !list) return;
    const check = () => {
      const tail = list.querySelector<HTMLElement>("[data-import-tail]");
      if (tail && tail.getBoundingClientRect().top - list.getBoundingClientRect().bottom <= list.clientHeight) browser.loadMore();
    };
    check(); list.addEventListener("scroll", check, { passive: true });
    const resize = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(check);
    resize?.observe(list);
    return () => { list.removeEventListener("scroll", check); resize?.disconnect(); };
  }, [open, browser.loadMore]);

  const select = (entry: ImportRow) => { if (!entry.member && (!foldersOnly || entry.kind === "folder")) browser.toggle(entry); };
  // LUB-CR-11: Enter/Space/ArrowRight belong to a focused nested checkbox or
  // chevron; letting them bubble would toggle-and-enter (or enter twice).
  const fromNestedControl = (target: EventTarget | null) =>
    target instanceof HTMLElement && Boolean(target.closest(".mp-import-check, .mp-import-chevron"));
  const handleListKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (fromNestedControl(event.target) && (event.key === "Enter" || event.key === " " || event.key === "Spacebar" || event.key === "ArrowRight")) return;
    const rows = browser.rows.filter((row) => !row.member || row.kind === "folder");
    const targetRow = (event.target as HTMLElement).closest<HTMLElement>("[data-entry-id]");
    const focusedId = targetRow?.dataset.entryId ?? browser.focusId;
    const currentIndex = Math.max(0, rows.findIndex((row) => row.id === focusedId));
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      const next = rows[Math.min(rows.length - 1, Math.max(0, currentIndex + (event.key === "ArrowDown" ? 1 : -1)))];
      if (next) { browser.setFocusId(next.id); rowRefs.current.get(next.id)?.focus(); }
    } else if (event.key === " " || event.key === "Spacebar") {
      event.preventDefault(); const row = rows.find((item) => item.id === focusedId); if (row) select(row);
    } else if (event.key === "Enter" || event.key === "ArrowRight") {
      const row = browser.rows.find((item) => item.id === focusedId); if (row?.kind === "folder") { event.preventDefault(); browser.enter(row); }
      else if (event.key === "Enter" && row && !row.member) { event.preventDefault(); select(row); }
    } else if ((event.key === "ArrowLeft" || event.key === "Backspace" || (event.altKey && event.key === "ArrowLeft")) && browser.path.length > 1) {
      event.preventDefault(); browser.back();
    }
  };

  // TODO(COL-4 performance): virtualize the retained rows if one folder exceeds 1,000 loaded entries.
  const selected = [...browser.selected.values()];
  const folderCount = new Set(selected.map((entry) => browser.selectedParent(entry.id))).size;
  return <Dialog open={open} labelledBy="collection-import-title" className="mp-collection-import" originElement={originElement} pending={pending} onClose={onClose}>
    <header className="mp-dialog-header mp-collection-import-header">
      <button type="button" className="mp-dialog-back mp-press" aria-label="返回" disabled={(browser.path.length <= 1 && !browser.isSearching) || pending} onClick={() => browser.isSearching ? browser.setSearchQuery("") : browser.back()}><Icon name="chevron-left" size={18} /></button>
      <h2 id="collection-import-title">{title ?? `导入到「${collectionName}」`}</h2>
    </header>
    <div className="mp-import-search">
      <Icon name="search" size={15} />
      <input
        ref={searchInputRef}
        type="search"
        value={browser.searchQuery}
        disabled={pending}
        aria-label="搜索云盘文件或文件夹"
        placeholder="搜索云盘文件或文件夹…"
        onChange={(event) => browser.setSearchQuery(event.target.value)}
        onKeyDown={(event) => {
          if (event.key === "Escape" && browser.searchQuery) {
            event.preventDefault();
            event.stopPropagation();
            browser.setSearchQuery("");
          } else if (event.key === "ArrowDown") {
            event.preventDefault();
            focusRow(browser.focusId);
          }
        }}
      />
      {browser.searchQuery ? (
        <button type="button" className="mp-import-search-clear" aria-label="清空搜索" onClick={() => { browser.setSearchQuery(""); searchInputRef.current?.focus(); }}>
          <Icon name="x" size={14} />
        </button>
      ) : null}
    </div>
    <nav className="mp-import-crumbs" aria-label="云盘位置">
      {browser.isSearching ? (
        <>
          <span className="mp-import-search-label">搜索「{browser.searchQuery.trim()}」的结果</span>
          <button type="button" className="mp-dialog-location" onClick={() => browser.setSearchQuery("")}>返回文件夹</button>
        </>
      ) : (
        <>
          {browser.path.map((crumb: ImportFolder, index) => <span key={crumb.id ?? "root"}>
            {index > 0 ? <span aria-hidden="true"> / </span> : null}
            <button type="button" aria-current={index === browser.path.length - 1 ? "page" : undefined} onClick={() => index < browser.path.length - 1 && browser.back(index)}>{index === 0 ? "全部文件" : crumb.name}</button>
          </span>)}
        </>
      )}
    </nav>
    <div ref={listRef} className="mp-import-list" role="listbox" aria-label="云盘项目" aria-multiselectable="true" tabIndex={-1} onKeyDown={handleListKeyDown}>
      {browser.loadStatus === "loading" && browser.rows.length === 0 ? <p className="mp-import-status">{browser.isSearching ? "正在搜索…" : "正在读取文件夹…"}</p> : null}
      {browser.loadStatus === "error" && browser.rows.length === 0 ? <p className="mp-import-status"><Button size="sm" onClick={() => browser.retry()}>重试</Button></p> : null}
      {browser.rows.filter((entry) => !foldersOnly || entry.kind === "folder").map((entry) => {
        const checked = entry.member || browser.selected.has(entry.id);
        const subtitle = browser.isSearching && entry.locationLabel
          ? entry.locationLabel
          : entry.kind === "folder"
            ? (entry.previewChildren ? `文件夹，${entry.previewChildren.length} 项` : "文件夹")
            : null;
        return <div key={entry.id} ref={(node) => { if (node) rowRefs.current.set(entry.id, node); else rowRefs.current.delete(entry.id); }}
          role="option" aria-selected={checked} aria-disabled={entry.member && entry.kind !== "folder" || undefined} tabIndex={(!entry.member || entry.kind === "folder") && browser.focusId === entry.id ? 0 : -1}
          data-entry-id={entry.id} data-selected={checked ? "true" : "false"} data-member={entry.member ? "true" : undefined}
          // CONS-R14/R10: single click selects/toggles; double-click and Enter enter a folder.
          onFocus={() => browser.setFocusId(entry.id)} onClick={() => { browser.setFocusId(entry.id); select(entry); }} onDoubleClick={(event) => { if (fromNestedControl(event.target)) return; if (entry.kind === "folder") browser.enter(entry); }}>
          <button type="button" className="mp-import-check" aria-label={entry.member ? `${entry.name} ${foldersOnly ? "已在影库中" : "已在合集中"}` : `${checked ? "取消选择" : "选择"} ${entry.name}`} aria-pressed={entry.member ? undefined : checked} disabled={entry.member || pending} onClick={(event) => { event.stopPropagation(); select(entry); }}><Icon name="check" size={13} /></button>
          <span className="mp-import-kind"><EntryIcon entry={entry} /></span>
          <span className="mp-import-name">{entry.name}{subtitle ? <small>{subtitle}</small> : null}</span>
          {entry.member ? <span className="mp-import-member">{foldersOnly ? "已在影库中" : "已在合集中"}</span> : <span className="mp-import-size">{entry.kind === "folder" ? "" : formatByteSize(entry.sizeBytes, entry.kind, "未知")}</span>}
          <span className="mp-import-chevron">{entry.kind === "folder" ? <button type="button" aria-label={`进入 ${entry.name}`} disabled={pending} onClick={(event) => { event.stopPropagation(); browser.enter(entry); }}><Icon name="chevron-right" size={16} /></button> : null}</span>
        </div>;
      })}
      {browser.loadStatus === "ready" && browser.rows.length === 0 ? <p className="mp-import-status">{browser.isSearching ? `未找到与「${browser.searchQuery.trim()}」匹配的项目` : "此文件夹为空"}</p> : null}
      {browser.appendStatus === "error" ? <p className="mp-import-status"><Button size="sm" onClick={browser.loadMore}>重试</Button></p> : null}
      {browser.appendStatus === "stopped" ? <p className="mp-import-status">分页已停止，请返回后重试。</p> : null}
      {browser.notice ? <p className="mp-import-notice" role="status">{browser.notice}</p> : null}
      {error ? <p className="mp-import-error" role="alert">{error}</p> : null}
      <div data-import-tail="true" aria-hidden="true" />
    </div>
    {footer ?? <footer className="mp-dialog-footer mp-import-footer">
      <div className="mp-import-tray" aria-live="polite" aria-atomic="true" aria-label={`已选 ${selected.length} 项，来自 ${folderCount} 个文件夹`}>
        <span className="mp-import-stack" aria-hidden="true">{selected.slice(0, 3).map((entry) => <span key={entry.id}><EntryIcon entry={entry} size={16} /></span>)}</span>
        <span>已选 <strong>{selected.length}</strong> 项，来自 <strong>{folderCount}</strong> 个文件夹</span>
      </div>
      <div className="mp-import-actions"><Button variant="secondary" data-dialog-cancel disabled={pending}>取消</Button><Button variant="primary" disabled={selected.length === 0 || pending} onClick={onConfirm}>导入 {selected.length} 项</Button></div>
    </footer>}
  </Dialog>;
}
