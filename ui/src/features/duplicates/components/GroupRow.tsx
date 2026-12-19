import { ActionButton, Icon, IconButton } from "../../../components";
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
      <ActionButton intent="link"
        className={`mp-duplicate-keep${keep ? " is-keep" : " is-trash"}`}
        aria-label={t.keepThisOne}
        aria-pressed={keep}
        disabled={keep && !canToggleOff}
        onClick={onKeep}
      >
        {keep ? t.keepBadge : t.trashBadge}
      </ActionButton>
      <div className="mp-duplicate-name-cell">
        <Truncate as="span" className="mp-duplicate-name" text={entry.name} />
        {entry.starred || entry.inCollections > 0 ? (
          <span className="mp-duplicate-badges">
            {entry.starred ? t.starred : ""}
            {entry.inCollections ? t.collectionCount(entry.inCollections) : ""}
          </span>
        ) : null}
      </div>
      <div className="mp-duplicate-meta">
        <Truncate as="span" className="mp-duplicate-path" text={entry.parentPath || t.rootDirectory} />
        <span className="mp-duplicate-meta-sep" aria-hidden="true">·</span>
        <span className="mp-duplicate-time">
          {entry.createdAt ? formatDetailTime(Date.parse(entry.createdAt), { dateOnly: true }) : t.unknownUploadTime}
        </span>
      </div>
      {onOpenFolder && entry.parentId ? (
        <IconButton
          size="sm"
          label={t.openContainingFolder}
          className="mp-duplicate-open"
          onClick={() => onOpenFolder(entry)}
        >
          <Icon name="folder-open" size={15} />
        </IconButton>
      ) : (
        <span className="mp-duplicate-open-placeholder" />
      )}
    </div>
  );
}
