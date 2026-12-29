import { useState } from "react";
import { Button, Checkbox } from "../../../components";
import { Thumb } from "../../../components/Thumb";
import type { DuplicateEntry, DuplicateGroup } from "../../../domain/duplicates";
import { formatByteSize } from "../../../domain/format";
import type { GroupBoxState } from "../../../domain/keepPolicy";
import type { KeepReason } from "../../../domain/keepRules";
import { zhCN } from "../../../locales/zh-CN";
import { GroupRow } from "./GroupRow";

const t = zhCN.duplicates;
const DEFAULT_VISIBLE_ROWS = 4;

export function GroupCard({
  group,
  included,
  deleteIds,
  reasons = {},
  boxState,
  thumbnailUrl,
  pending,
  onToggleInclude,
  onToggleCopy,
  onCleanGroup,
  onOpenFolder,
}: {
  group: DuplicateGroup;
  included: boolean;
  deleteIds: ReadonlySet<string>;
  reasons?: Readonly<Record<string, KeepReason>>;
  boxState: GroupBoxState;
  thumbnailUrl?: string | null;
  pending?: boolean;
  onToggleInclude: (checked: boolean) => void;
  onToggleCopy: (id: string) => void;
  onCleanGroup?: () => void;
  onOpenFolder?: (entry: DuplicateEntry) => void;
}) {
  const [expanded, setExpanded] = useState(false);
  const entries = expanded ? group.entries : group.entries.slice(0, DEFAULT_VISIBLE_ROWS);
  const protectedCount = group.entries.filter((entry) => entry.starred || entry.inCollections > 0).length;
  const deleteCount = group.entries.filter((entry) => included && deleteIds.has(entry.id)).length;
  const keepNone = included && group.entries.length > 0 && deleteCount === group.entries.length;
  const primaryName = group.entries[0]?.name ?? "";
  const ext = primaryName.includes(".") ? primaryName.split(".").pop()?.slice(0, 4).toUpperCase() : "FILE";

  return (
    <article className={`mp-duplicate-card${included ? "" : " is-skipped"}`}>
      <header className="mp-duplicate-card-head">
        <div className="mp-duplicate-card-head-left">
          <Checkbox
            checked={boxState === "checked"}
            indeterminate={boxState === "indeterminate"}
            onChange={onToggleInclude}
            label={t.groupIncludeLabel}
            hideLabel
          />
          {thumbnailUrl ? (
            <Thumb className="mp-duplicate-thumb" src={thumbnailUrl} alt="" fallback={<span className="mp-duplicate-thumb-fallback" aria-hidden="true">{ext}</span>} />
          ) : (
            <span className="mp-duplicate-thumb-fallback" aria-hidden="true">{ext}</span>
          )}
          <div className="mp-duplicate-card-meta">
            <strong className="mp-duplicate-card-title">
              {formatByteSize(group.sizeBytes, "file", "", { compact: true })} × {group.entries.length}
            </strong>
            <span className="mp-duplicate-card-sub">
              {t.reclaimable(formatByteSize(group.sizeBytes * deleteCount, "file", "", { compact: true }))}
            </span>
          </div>
        </div>
        <div className="mp-duplicate-card-head-right">
          {keepNone ? (
            <span className="mp-duplicate-protect-warn" role="status">{t.keepNoneWarning}</span>
          ) : protectedCount > 1 ? (
            <span className="mp-duplicate-protect-warn" role="status">{t.needsManualChoice}</span>
          ) : null}
          {onCleanGroup ? (
            <Button variant="secondary" size="sm" disabled={pending || deleteCount === 0} onClick={onCleanGroup}>
              {t.cleanThisGroup}
            </Button>
          ) : null}
        </div>
      </header>
      <div className="mp-duplicate-rows">
        {entries.map((entry) => {
          const checked = included && deleteIds.has(entry.id);
          return (
            <GroupRow
              key={entry.id}
              entry={entry}
              checked={checked}
              reason={included ? reasons[entry.id] : undefined}
              pending={pending}
              onToggle={() => onToggleCopy(entry.id)}
              onOpenFolder={onOpenFolder}
            />
          );
        })}
      </div>
      {group.entries.length > DEFAULT_VISIBLE_ROWS ? (
        <Button
          variant="ghost"
          size="sm"
          className="mp-duplicate-expand"
          aria-expanded={expanded}
          onClick={() => setExpanded((value) => !value)}
        >
          {expanded ? t.collapse : t.showRemaining(group.entries.length - DEFAULT_VISIBLE_ROWS)}
        </Button>
      ) : null}
    </article>
  );
}
