import type { DuplicateEntry } from "../../../domain/duplicates";
import { zhCN } from "../../../locales/zh-CN";

const t = zhCN.duplicates;

export function GroupRow({ entry, keep, onKeep, onOpenFolder }: {
  entry: DuplicateEntry; keep: boolean; onKeep: () => void; onOpenFolder?: (entry: DuplicateEntry) => void;
}) {
  return <div className="mp-duplicate-row">
    <button type="button" className={`mp-duplicate-keep${keep ? " is-keep" : ""}`} aria-pressed={keep} onClick={onKeep}>{t.keepThisOne}</button>
    <span className="mp-duplicate-name">{entry.name}</span>
    <span className="mp-duplicate-path">{entry.parentPath || t.rootDirectory}</span>
    <span className="mp-duplicate-time">{entry.createdAt ? new Date(entry.createdAt).toLocaleDateString() : t.unknownUploadTime}</span>
    <span className="mp-duplicate-badges">{entry.starred ? t.starred : ""}{entry.inCollections ? t.collectionCount(entry.inCollections) : ""}</span>
    {onOpenFolder && entry.parentId ? <button type="button" className="mp-duplicate-open" onClick={() => onOpenFolder(entry)}>{t.openContainingFolder}</button> : null}
  </div>;
}
