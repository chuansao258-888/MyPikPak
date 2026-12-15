import { useId } from "react";
import { SegmentedControl, Select } from "../../../components";
import type { DuplicateScope, KeepStrategy } from "../../../domain/duplicates";
import { zhCN } from "../../../locales/zh-CN";

const t = zhCN.duplicates;

export function DuplicatesToolbar({
  scope,
  folderScope,
  onScope,
  minSize,
  onMinSize,
  strategy,
  onStrategy,
}: {
  scope: DuplicateScope;
  folderScope: DuplicateScope | null;
  onScope: (scope: DuplicateScope) => void;
  minSize: number;
  onMinSize: (value: number) => void;
  strategy: KeepStrategy;
  onStrategy: (value: KeepStrategy) => void;
}) {
  const minSizeId = useId();
  const strategyId = useId();

  return (
    <div className="mp-duplicates-controls" aria-label={t.filterAriaLabel}>
      {folderScope ? (
        <SegmentedControl
          className="mp-lit"
          ariaLabel={t.scopeLabel}
          value={scope.kind === "folder" ? "folder" : "all"}
          onChange={(next) => onScope(next === "folder" ? folderScope : { kind: "all" })}
          options={[
            { value: "folder", label: t.currentFolder },
            { value: "all", label: t.scopeAll },
          ]}
        />
      ) : null}
      <div className="mp-duplicates-selects">
        <div className="mp-duplicates-select-field">
          <label htmlFor={minSizeId}>{t.minSizeLabel}</label>
          <Select id={minSizeId} size="sm" value={String(minSize)} onChange={(val) => onMinSize(Number(val))}>
            <option value="0">{t.minSizeUnlimited}</option>
            <option value="1048576">1 MB</option>
            <option value="10485760">10 MB</option>
            <option value="104857600">100 MB</option>
            <option value="1073741824">1 GB</option>
          </Select>
        </div>
        <div className="mp-duplicates-select-field">
          <label htmlFor={strategyId}>{t.strategyLabel}</label>
          <Select id={strategyId} size="sm" value={strategy} onChange={(val) => onStrategy(val as KeepStrategy)}>
            <option value="oldest">{t.strategyOldest}</option>
            <option value="newest">{t.strategyNewest}</option>
            <option value="shortest-path">{t.strategyShortestPath}</option>
            <option value="preferred-folder">{t.strategyPreferredFolder}</option>
            <option value="clean-name">{t.strategyCleanName}</option>
          </Select>
        </div>
      </div>
    </div>
  );
}
