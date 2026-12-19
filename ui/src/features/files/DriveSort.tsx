import { MenuItem } from "../../components/MenuItem";
import { SortMenu } from "../../components/SortMenu";
import { zhCN } from "../../locales/zh-CN";
import type { DriveQueryOptions, DriveSortDirection, DriveSortField } from "./state/types";

const SORTS: Array<{ value: string; label: string }> = [
  { value: "name-asc", label: zhCN.files.sortNameAsc },
  { value: "name-desc", label: zhCN.files.sortNameDesc },
  { value: "modifiedAt-desc", label: zhCN.files.sortModifiedDesc },
  { value: "modifiedAt-asc", label: zhCN.files.sortModifiedAsc },
  { value: "sizeBytes-desc", label: zhCN.files.sortSizeDesc },
  { value: "sizeBytes-asc", label: zhCN.files.sortSizeAsc },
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
    menuExtra={(close) => <MenuItem role="menuitemcheckbox" checked={query.foldersFirst} className="mp-folders-first"
      onClick={() => { close(true); onChange({ foldersFirst: !query.foldersFirst }); }}>
      {zhCN.files.folderFirst}<span className="mp-toggle" aria-hidden="true" />
    </MenuItem>}
  />;
}
