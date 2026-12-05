import type { DuplicateScope, KeepStrategy } from "../../../domain/duplicates";

export function DuplicatesToolbar({ scope, onScope, category, onCategory, minSize, onMinSize, strategy, onStrategy }: {
  scope: DuplicateScope; onScope: (scope: DuplicateScope) => void; category: string; onCategory: (value: string) => void;
  minSize: number; onMinSize: (value: number) => void; strategy: KeepStrategy; onStrategy: (value: KeepStrategy) => void;
}) {
  return <div className="mp-duplicates-toolbar" aria-label="重复文件筛选">
    <label>范围<select value={scope.kind === "folder" ? "folder" : "all"} disabled={scope.kind === "entries"} onChange={(e) => onScope(e.target.value === "folder" && scope.kind === "folder" ? scope : { kind: "all" })}><option value="all">全部文件</option><option value="folder">当前文件夹</option></select></label>
    <label>类型<select value={category} onChange={(e) => onCategory(e.target.value)}><option value="">全部类型</option>{[["video","视频"],["image","图片"],["audio","音频"],["doc","文档"],["archive","压缩包"],["other","其他"]].map(([value,label]) => <option key={value} value={value}>{label}</option>)}</select></label>
    <label>最小大小<select value={minSize} onChange={(e) => onMinSize(Number(e.target.value))}><option value={0}>不限</option><option value={1_048_576}>1 MB</option><option value={10_485_760}>10 MB</option><option value={104_857_600}>100 MB</option><option value={1_073_741_824}>1 GB</option></select></label>
    <label>保留策略<select value={strategy} onChange={(e) => onStrategy(e.target.value as KeepStrategy)}><option value="oldest">最早上传</option><option value="newest">最近上传</option><option value="shortest-path">路径最短</option><option value="preferred-folder">优先指定文件夹</option><option value="clean-name">名称优先无副本标记</option></select></label>
  </div>;
}
