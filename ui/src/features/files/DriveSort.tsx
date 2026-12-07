import { useState } from "react";
import { Icon, IconButton } from "../../components";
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
}: {
  compact: boolean;
  query: DriveQueryOptions;
  onChange: (query: Partial<DriveQueryOptions>) => void;
}) {
  const [menu, setMenu] = useState<HTMLButtonElement | null>(null);
  const anchorBox = menu?.getBoundingClientRect();
  const title = SORTS.find(([field, direction]) => query.sortField === field && query.sortDirection === direction)?.[2];
  const close = (restore: boolean) => {
    if (restore) menu?.focus({ preventScroll: true });
    setMenu(null);
  };

  return <>
    {compact ? <IconButton size="md" label={zhCN.files.sort} className="mp-sort-icon mp-press"
      aria-haspopup="menu" aria-expanded={Boolean(menu)} onClick={(event) => {
        if (menu) close(true);
        else setMenu(event.currentTarget);
      }}><Icon name="sort" size={18} /></IconButton> : <button type="button" className="mp-sort-trigger mp-press"
      aria-label={zhCN.files.sort} aria-haspopup="menu" aria-expanded={Boolean(menu)} onClick={(event) => {
        if (menu) close(true);
        else setMenu(event.currentTarget);
      }}><span>{title}</span><Icon name="chevron-right" size={14} /></button>}
    {menu && anchorBox ? (
      <DriveMenu className="mp-sort-popover"
        anchor={menu}
        label="排序方式"
        position={{
          left: compact ? Math.max(8, anchorBox.right - 248) : anchorBox.left,
          top: anchorBox.bottom + 7,
        }} transformOrigin={compact ? "top right" : "top left"} onClose={close}>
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
      </DriveMenu>
    ) : null}
  </>;
}
