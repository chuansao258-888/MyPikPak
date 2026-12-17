import { useState } from "react";
import { Button, Checkbox } from "../../../components";
import { Thumb } from "../../../components/Thumb";
import type { DuplicateEntry, DuplicateGroup } from "../../../domain/duplicates";
import { formatByteSize } from "../../../domain/format";
import { zhCN } from "../../../locales/zh-CN";
import { GroupRow } from "./GroupRow";

const t = zhCN.duplicates;
const DEFAULT_VISIBLE_ROWS = 4;

export function GroupCard({
  group,
  included,
  keepId,
  keepIds,
  thumbnailUrl,
  pending,
  onToggleInclude,
  onKeep,
  onCleanGroup,
  onOpenFolder,
}: {
  group: DuplicateGroup;
  included: boolean;
  keepId: string;
  keepIds: ReadonlySet<string>;
  thumbnailUrl?: string | null;
  pending?: boolean;
  onToggleInclude: (checked: boolean) => void;
  onKeep: (id: string) => void;
  onCleanGroup?: () => void;
  onOpenFolder?: (entry: DuplicateEntry) => void;
}) {
  const [expanded, setExpanded] = useState(false);
  const entries = expanded ? group.entries : group.entries.slice(0, DEFAULT_VISIBLE_ROWS);
  const protectedCount = group.entries.filter((entry) => entry.starred || entry.inCollections > 0).length;
  const effectiveKeepCount = group.entries.filter((entry) => keepIds.has(entry.id) || (!keepIds.size && entry.id === keepId)).length;
  const deleteCount = Math.max(0, group.entries.length - effectiveKeepCount);
  const primaryName = group.entries[0]?.name ?? "";
  const ext = primaryName.includes(".") ? primaryName.split(".").pop()?.slice(0, 4).toUpperCase() : "FILE";

  return (
    <article className={`mp-duplicate-card${included ? "" : " is-skipped"}`}>
      <header className="mp-duplicate-card-head">
        <div className="mp-duplicate-card-head-left">
          <Checkbox
            checked={included}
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
          {protectedCount > 1 ? (
            <span className="mp-duplicate-protect-warn" role="status">{t.needsManualChoice}</span>
          ) : null}
          {onCleanGroup && deleteCount > 0 ? (
            <Button variant="secondary" size="sm" disabled={pending} onClick={onCleanGroup}>
              {t.cleanThisGroup}
            </Button>
          ) : null}
        </div>
      </header>
      <div className="mp-duplicate-rows">
        {entries.map((entry) => {
          const isKeep = keepIds.has(entry.id) || (!keepIds.size && entry.id === keepId);
          return (
            <GroupRow
              key={entry.id}
              entry={entry}
              keep={isKeep}
              canToggleOff={effectiveKeepCount > 1}
              onKeep={() => onKeep(entry.id)}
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
