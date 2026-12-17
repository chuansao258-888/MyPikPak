import { Truncate } from "../../../components/Truncate";
import { formatDetailTime } from "../../../domain/format";
import type { DuplicateEntry } from "../../../domain/duplicates";
import { zhCN } from "../../../locales/zh-CN";

const t = zhCN.duplicates;

export function GroupRow({
  entry,
  keep,
  canToggleOff,
  onKeep,
  onOpenFolder,
}: {
  entry: DuplicateEntry;
  keep: boolean;
  canToggleOff: boolean;
  onKeep: () => void;
  onOpenFolder?: (entry: DuplicateEntry) => void;
}) {
  return (
    <div className={`mp-duplicate-row${keep ? " is-keep" : " is-trash"}`}>
      <button
        type="button"
        className={`mp-duplicate-keep${keep ? " is-keep" : " is-trash"}`}
        aria-label={t.keepThisOne}
        aria-pressed={keep}
        disabled={keep && !canToggleOff}
        onClick={onKeep}
      >
        {keep ? t.keepBadge : t.trashBadge}
      </button>
      <div className="mp-duplicate-name-cell">
        <Truncate as="span" className="mp-duplicate-name" text={entry.name} />
        {entry.starred || entry.inCollections > 0 ? (
          <span className="mp-duplicate-badges">
            {entry.starred ? t.starred : ""}
            {entry.inCollections ? t.collectionCount(entry.inCollections) : ""}
          </span>
        ) : null}
      </div>
      <Truncate as="span" className="mp-duplicate-path" text={entry.parentPath || t.rootDirectory} />
      <span className="mp-duplicate-time">
        {entry.createdAt ? formatDetailTime(Date.parse(entry.createdAt), { dateOnly: true }) : t.unknownUploadTime}
      </span>
      {onOpenFolder && entry.parentId ? (
        <button type="button" className="mp-duplicate-open" onClick={() => onOpenFolder(entry)}>
          {t.openContainingFolder}
        </button>
      ) : (
        <span />
      )}
    </div>
  );
}
