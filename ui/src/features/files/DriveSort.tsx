import { useState } from "react";
import { Icon } from "../../components";
import { zhCN } from "../../locales/zh-CN";
import { DriveMenu } from "./DriveMenu";
import type { DriveQueryOptions, DriveSortDirection, DriveSortField } from "./state/types";

const SORTS: [DriveSortField, DriveSortDirection, string][] = [
  ["name", "asc", "名称（升序）"],
  ["name", "desc", "名称（降序）"],
  ["modifiedAt", "desc", "修改时间（最新优先）"],
  ["modifiedAt", "asc", "修改时间（最早优先）"],
  ["sizeBytes", "desc", "大小（从大到小）"],
  ["sizeBytes", "asc", "大小（从小到大）"],
];

export function DriveSort({
  compact,
  query,
  onChange,
  onCreate,
  onUpload,
  orderSettingGlobal = false,
  onToggleOrderGlobal,
}: {
  compact: boolean;
  onCreate?: (origin: HTMLElement | null) => void;
  onUpload?: (mode: "files" | "folder") => void;
  query: DriveQueryOptions;
  onChange: (query: Partial<DriveQueryOptions>) => void;
  orderSettingGlobal?: boolean;
  onToggleOrderGlobal?: () => void;
}) {
  const [menu, setMenu] = useState<{ anchor: HTMLButtonElement; level: "more" | "sort" | "upload" } | null>(null);
  const anchorBox = menu?.anchor.getBoundingClientRect();
  const title = SORTS.find(([field, direction]) => query.sortField === field && query.sortDirection === direction)?.[2];
  const close = (restore: boolean) => {
    if (restore) menu?.anchor.focus({ preventScroll: true });
    setMenu(null);
  };

  return <>
    <button type="button" className={compact ? "mp-toolbar-more mp-press" : "mp-sort-trigger mp-press"}
      aria-label={compact ? zhCN.files.more : zhCN.files.sort} aria-haspopup="menu" aria-expanded={Boolean(menu)}
      onClick={(event) => {
        if (menu) close(true);
        else setMenu({ anchor: event.currentTarget, level: compact ? "more" : "sort" });
      }}>
      {compact ? <Icon name="ellipsis" /> : <><span>{title}</span><Icon name="chevron-right" size={14} /></>}
    </button>
    {menu && anchorBox ? (
      <DriveMenu className={menu.level === "sort" ? "mp-sort-popover" : "mp-more-popover"}
        anchor={menu.anchor}
        label={menu.level === "more" ? zhCN.files.more
          : menu.level === "upload" ? zhCN.uploads.title : "排序方式"}
        position={{
          left: compact ? Math.max(8, anchorBox.right - (menu.level === "sort" ? 248 : 160)) : anchorBox.left,
          top: anchorBox.bottom + 7,
        }} transformOrigin={compact ? "top right" : "top left"} onClose={close}>
        {menu.level === "more" ? <>
          {onCreate ? (
            <button type="button" role="menuitem" onClick={() => { close(true); onCreate(menu.anchor); }}>
              <Icon name="plus" size={16} />
              {zhCN.files.newFolder}
            </button>
          ) : null}
          {onUpload ? (
            <button type="button" role="menuitem" onClick={() => setMenu({ ...menu, level: "upload" })}>
              {zhCN.uploads.toolbar}
            </button>
          ) : null}
          <button type="button" role="menuitem" onClick={() => setMenu({ ...menu, level: "sort" })}>
            {zhCN.files.sort}
          </button>
        </> : menu.level === "upload" && onUpload ? <>
          {(["files", "folder"] as const).map((mode) => (
            <button key={mode} type="button" role="menuitem"
              onClick={() => { close(true); onUpload(mode); }}>
              <Icon name={mode === "files" ? "doc" : "folder"} size={16} />
              {zhCN.uploads.pick[mode]}
            </button>
          ))}
        </> : <>
          <div className="mp-sort-heading">排序方式</div>
          {SORTS.map(([sortField, sortDirection, label]) => (
            <button key={label} type="button" role="menuitemradio"
              aria-checked={query.sortField === sortField && query.sortDirection === sortDirection}
              onClick={() => { close(true); onChange({ sortField, sortDirection }); }}>
              {label}
            </button>
          ))}
          <button className="mp-folders-first" type="button" role="menuitemcheckbox" aria-checked={query.foldersFirst}
            onClick={() => { close(true); onChange({ foldersFirst: !query.foldersFirst }); }}>
            文件夹优先<span className="mp-toggle" aria-hidden="true" />
          </button>
          {onToggleOrderGlobal ? (
            <button className="mp-folders-first" type="button" role="menuitemcheckbox" aria-checked={orderSettingGlobal}
              onClick={() => { close(true); onToggleOrderGlobal(); }}>
              应用到所有文件夹<span className="mp-toggle" aria-hidden="true" />
            </button>
          ) : null}
        </>}
      </DriveMenu>
    ) : null}
  </>;
}
