import type { DuplicateScope, KeepStrategy } from "../../../domain/duplicates";
import { zhCN } from "../../../locales/zh-CN";

const t = zhCN.duplicates;

const categoryOptions = [
  ["video", t.categoryVideo],
  ["image", t.categoryImage],
  ["audio", t.categoryAudio],
  ["doc", t.categoryDoc],
  ["archive", t.categoryArchive],
  ["other", t.categoryOther],
] as const;

export function DuplicatesToolbar({ scope, onScope, category, onCategory, minSize, onMinSize, strategy, onStrategy }: {
  scope: DuplicateScope; onScope: (scope: DuplicateScope) => void; category: string; onCategory: (value: string) => void;
  minSize: number; onMinSize: (value: number) => void; strategy: KeepStrategy; onStrategy: (value: KeepStrategy) => void;
}) {
  return <div className="mp-duplicates-toolbar" aria-label={t.filterAriaLabel}>
    <label>{t.scopeLabel}<select value={scope.kind === "folder" ? "folder" : "all"} disabled={scope.kind === "entries"} onChange={(e) => onScope(e.target.value === "folder" && scope.kind === "folder" ? scope : { kind: "all" })}><option value="all">{t.scopeAll}</option><option value="folder">{t.currentFolder}</option></select></label>
    <label>{t.categoryLabel}<select value={category} onChange={(e) => onCategory(e.target.value)}><option value="">{t.allCategories}</option>{categoryOptions.map(([value,label]) => <option key={value} value={value}>{label}</option>)}</select></label>
    <label>{t.minSizeLabel}<select value={minSize} onChange={(e) => onMinSize(Number(e.target.value))}><option value={0}>{t.minSizeUnlimited}</option><option value={1_048_576}>1 MB</option><option value={10_485_760}>10 MB</option><option value={104_857_600}>100 MB</option><option value={1_073_741_824}>1 GB</option></select></label>
    <label>{t.strategyLabel}<select value={strategy} onChange={(e) => onStrategy(e.target.value as KeepStrategy)}><option value="oldest">{t.strategyOldest}</option><option value="newest">{t.strategyNewest}</option><option value="shortest-path">{t.strategyShortestPath}</option><option value="preferred-folder">{t.strategyPreferredFolder}</option><option value="clean-name">{t.strategyCleanName}</option></select></label>
  </div>;
}
