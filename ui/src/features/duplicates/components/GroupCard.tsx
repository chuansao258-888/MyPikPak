import { useState } from "react";
import type { DuplicateEntry, DuplicateGroup } from "../../../domain/duplicates";
import { formatByteSize } from "../../../domain/format";
import { GroupRow } from "./GroupRow";

export function GroupCard({ group, keepId, keepIds, thumbnailUrl, onKeep, onOpenFolder }: {
  group: DuplicateGroup; keepId: string; keepIds: ReadonlySet<string>; thumbnailUrl?: string | null; onKeep: (id: string) => void; onOpenFolder?: (entry: DuplicateEntry) => void;
}) {
  const [expanded, setExpanded] = useState(false);
  const entries = expanded ? group.entries : group.entries.slice(0, 2);
  const protectedCount = group.entries.filter((entry) => entry.starred || entry.inCollections > 0).length;
  return <article className="mp-duplicate-card">
    <header>{thumbnailUrl ? <img width="36" height="36" src={thumbnailUrl} alt="" /> : null}<div><strong>{formatByteSize(group.sizeBytes, "file", "", { compact: true })} × {group.entries.length}</strong><span>可释放 {formatByteSize(group.sizeBytes * Math.max(0, group.entries.length - 1), "file", "", { compact: true })}</span></div>
      {protectedCount > 1 ? <span role="status">多份受保护，请手动选择</span> : null}</header>
    <div className="mp-duplicate-rows">{entries.map((entry) => <GroupRow key={entry.id} entry={entry} keep={keepIds.has(entry.id) || (!keepIds.size && entry.id === keepId)} onKeep={() => onKeep(entry.id)} onOpenFolder={onOpenFolder} />)}</div>
    {group.entries.length > 2 ? <button type="button" className="mp-duplicate-expand" onClick={() => setExpanded((value) => !value)}>{expanded ? "收起" : `显示其余 ${group.entries.length - 2} 份`}</button> : null}
  </article>;
}
