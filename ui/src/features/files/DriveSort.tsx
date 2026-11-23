import { useState } from "react";
import { Icon } from "../../components";
import { zhCN } from "../../locales/zh-CN";
import { DriveMenu } from "./DriveMenu";
import type { DriveQueryOptions, DriveSortDirection, DriveSortField } from "./types";

const SORTS: [DriveSortField, DriveSortDirection, string][] = [
  ["name", "asc", "名称（升序）"],
  ["name", "desc", "名称（降序）"],
  ["modifiedAt", "desc", "修改时间（最新优先）"],
  ["modifiedAt", "asc", "修改时间（最早优先）"],
  ["sizeBytes", "desc", "大小（从大到小）"],
  ["sizeBytes", "asc", "大小（从小到大）"],
];

export function DriveSort({ compact, query, onChange, onCreate }: {
  compact: boolean;
  onCreate?: () => void;
  query: DriveQueryOptions;
  onChange: (query: Partial<DriveQueryOptions>) => void;
}) {
  const [menu, setMenu] = useState<{ anchor: HTMLButtonElement; level: "more" | "sort" } | null>(null);
  const anchorBox = menu?.anchor.getBoundingClientRect();
  const cutout = menu?.level === "sort"
    ? menu.anchor.closest(".mp-shell")?.querySelector(".mp-content-header")?.getBoundingClientRect()
    : undefined;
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
      <DriveMenu className={menu.level === "more" ? "mp-more-popover" : "mp-sort-popover"}
        anchor={menu.anchor} label={menu.level === "more" ? zhCN.files.more : "排序方式"}
        position={{
          left: compact ? Math.max(8, anchorBox.right - (menu.level === "more" ? 160 : 248)) : anchorBox.left,
          top: anchorBox.bottom + 7,
        }} cutout={cutout} onClose={close}>
        {menu.level === "more" ? <>
          {onCreate ? (
            <button type="button" role="menuitem" onClick={() => { close(true); onCreate(); }}>
              <Icon name="plus" size={16} />
              {zhCN.files.newFolder}
            </button>
          ) : null}
          <button type="button" role="menuitem" onClick={() => setMenu({ ...menu, level: "sort" })}>
            {zhCN.files.sort}
          </button>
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
        </>}
      </DriveMenu>
    ) : null}
  </>;
}
