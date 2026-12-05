import type { DuplicateEntry } from "../../../domain/duplicates";

export function GroupRow({ entry, keep, onKeep, onOpenFolder }: {
  entry: DuplicateEntry; keep: boolean; onKeep: () => void; onOpenFolder?: (entry: DuplicateEntry) => void;
}) {
  return <div className="mp-duplicate-row">
    <button type="button" className={`mp-duplicate-keep${keep ? " is-keep" : ""}`} aria-pressed={keep} onClick={onKeep}>保留这一份</button>
    <span className="mp-duplicate-name">{entry.name}</span>
    <span className="mp-duplicate-path">{entry.parentPath || "根目录"}</span>
    <span className="mp-duplicate-time">{entry.createdAt ? new Date(entry.createdAt).toLocaleDateString() : "上传时间未知"}</span>
    <span className="mp-duplicate-badges">{entry.starred ? "星标" : ""}{entry.inCollections ? ` 合集 ${entry.inCollections}` : ""}</span>
    {onOpenFolder && entry.parentId ? <button type="button" className="mp-duplicate-open" onClick={() => onOpenFolder(entry)}>打开所在文件夹</button> : null}
  </div>;
}
