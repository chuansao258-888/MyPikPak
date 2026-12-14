import { SortMenu } from "../../components/SortMenu";
import { zhCN } from "../../locales/zh-CN";
import type { DriveQueryOptions, DriveSortDirection, DriveSortField } from "./state/types";

const SORTS: Array<{ value: string; label: string }> = [
  { value: "name-asc", label: "名称（升序）" },
  { value: "name-desc", label: "名称（降序）" },
  { value: "modifiedAt-desc", label: "修改时间（最新优先）" },
  { value: "modifiedAt-asc", label: "修改时间（最早优先）" },
  { value: "sizeBytes-desc", label: "大小（从大到小）" },
  { value: "sizeBytes-asc", label: "大小（从小到大）" },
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
  return <SortMenu
    label={zhCN.files.sort}
    value={`${query.sortField}-${query.sortDirection}`}
    options={SORTS}
    compact={compact}
    onChange={(next) => {
      const [sortField, sortDirection] = next.split("-") as [DriveSortField, DriveSortDirection];
      onChange({ sortField, sortDirection });
    }}
    menuExtra={(close) => <button className="mp-folders-first" type="button" role="menuitemcheckbox" aria-checked={query.foldersFirst}
      onClick={() => { close(true); onChange({ foldersFirst: !query.foldersFirst }); }}>
      文件夹优先<span className="mp-toggle" aria-hidden="true" />
    </button>}
  />;
}
