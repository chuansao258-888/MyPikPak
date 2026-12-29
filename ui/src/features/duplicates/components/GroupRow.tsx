import { Checkbox, Icon, IconButton } from "../../../components";
import { Truncate } from "../../../components/Truncate";
import { formatDetailTime } from "../../../domain/format";
import type { DuplicateEntry } from "../../../domain/duplicates";
import type { KeepReason } from "../../../domain/keepRules";
import { zhCN } from "../../../locales/zh-CN";

const t = zhCN.duplicates;

// reuse-ignore: formats KeepReason into localized row copy; KeepRuleKind is the domain union
function reasonLabel(reason?: KeepReason): string | null {
  if (!reason) return null;
  switch (reason.kind) {
    case "keepWork": return t.reasonKeepWork;
    case "keepFolder": return t.reasonKeepFolder(reason.folderName);
    case "keepOldest": return t.reasonKeepOldest;
    case "keepNewest": return t.reasonKeepNewest;
    case "keepDeepest": return t.reasonKeepDeepest;
    case "deleteRoot": return t.reasonDeleteRoot;
    case "deleteSingle": return t.reasonDeleteSingle;
    case "deleteFolder": return t.reasonDeleteFolder(reason.folderName);
    case "deleteCopyName": return t.reasonDeleteCopyName;
  }
}

export function GroupRow({
  entry,
  checked,
  reason,
  pending,
  onToggle,
  onOpenFolder,
}: {
  entry: DuplicateEntry;
  checked: boolean;
  reason?: KeepReason;
  pending?: boolean;
  onToggle: () => void;
  onOpenFolder?: (entry: DuplicateEntry) => void;
}) {
  return (
    <div className={`mp-duplicate-row${checked ? " is-trash" : " is-keep"}`}>
      <div className="mp-duplicate-check">
        <Checkbox
          checked={checked}
          onChange={onToggle}
          disabled={pending}
          label={t.moveToTrashFileLabel(entry.name)}
          hideLabel
        />
      </div>
      <span className={`mp-duplicate-status${checked ? " is-trash" : " is-keep"}`}>
        {checked ? t.trashLabel : t.keepLabel}
      </span>
      <div className="mp-duplicate-name-cell">
        <Truncate as="span" className="mp-duplicate-name" text={entry.name} />
        {reasonLabel(reason) ? <span className="mp-duplicate-reason">{reasonLabel(reason)}</span> : null}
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
