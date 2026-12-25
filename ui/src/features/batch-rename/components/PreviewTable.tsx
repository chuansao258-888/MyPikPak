import { useState } from "react";
import { Button, Checkbox, Icon, Input } from "../../../components";
import { zhCN } from "../../../locales/zh-CN";
import type { ValidatedRow } from "../domain/validate";

interface PreviewTableProps {
  rows: readonly ValidatedRow[];
  excludedIds?: ReadonlySet<string>;
  onToggleExclude?: (entryId: string) => void;
  onEditManualName?: (entryId: string, name: string | null) => void;
  onMove(entryId: string, direction: -1 | 1): void;
  onReorder(fromIndex: number, toIndex: number): void;
}

const t = zhCN.batchRename;

function statusLabel(row: ValidatedRow, excluded: boolean): { text: string; tone: "ok" | "error" | "muted" | "warn" } {
  if (excluded) return { text: t.statusExcluded, tone: "muted" };
  if (row.status === "unchanged") return { text: t.statusUnchanged, tone: "muted" };
  if (row.status === "error") return { text: `${t.statusError}：${row.error ?? ""}`, tone: "error" };
  if (row.warning) return { text: `${t.statusReady} · ${row.warning}`, tone: "warn" };
  return { text: t.statusReady, tone: "ok" };
}

function diffSegments(original: string, next: string) {
  if (original === next) return null;
  let prefix = 0;
  const maxPrefix = Math.min(original.length, next.length);
  while (prefix < maxPrefix && original[prefix] === next[prefix]) prefix += 1;
  let suffix = 0;
  const maxSuffix = Math.min(original.length - prefix, next.length - prefix);
  while (
    suffix < maxSuffix
    && original[original.length - 1 - suffix] === next[next.length - 1 - suffix]
  ) {
    suffix += 1;
  }
  return {
    head: original.slice(0, prefix),
    removed: original.slice(prefix, original.length - suffix),
    added: next.slice(prefix, next.length - suffix),
    tail: suffix > 0 ? original.slice(original.length - suffix) : "",
  };
}

/** BRN-04/BRN-09: preview grid with diff highlight, row exclude, and inline manual tweak. */
export function PreviewTable({
  rows,
  excludedIds,
  onToggleExclude,
  onEditManualName,
  onMove,
  onReorder,
}: PreviewTableProps) {
  const [editingId, setEditingId] = useState<string | null>(null);
  const [draftName, setDraftName] = useState("");

  const commitEdit = (entryId: string) => {
    setEditingId(null);
    onEditManualName?.(entryId, draftName);
  };

  return (
    <section className="mp-batch-preview" aria-label={t.previewLabel}>
      <div className="mp-batch-preview-scroll">
        <table role="grid" className="mp-batch-grid" aria-readonly="true">
          <thead>
            <tr role="row">
              <th role="columnheader" scope="col">{t.columnOrder}</th>
              <th role="columnheader" scope="col">{t.columnOriginal}</th>
              <th role="columnheader" scope="col">{t.columnNew}</th>
              <th role="columnheader" scope="col">{t.columnStatus}</th>
            </tr>
          </thead>
          <tbody>
            {rows.map((row, index) => {
              const excluded = Boolean(excludedIds?.has(row.entry.id));
              const status = statusLabel(row, excluded);
              const diff = excluded ? null : diffSegments(row.originalName, row.newName);
              const isEditing = editingId === row.entry.id;
              return (
                <tr key={row.entry.id} role="row" draggable={row.status !== "unchanged" && !excluded && !isEditing}
                  className={`mp-batch-row mp-batch-row--${status.tone}${excluded ? " mp-batch-row--excluded" : ""}`}
                  onDragStart={(event) => event.dataTransfer.setData("text/plain", String(index))}
                  onDragOver={(event) => event.preventDefault()}
                  onDrop={(event) => {
                    event.preventDefault();
                    const from = Number(event.dataTransfer.getData("text/plain"));
                    if (Number.isInteger(from)) onReorder(from, index);
                  }}>
                  <td role="gridcell" className="mp-batch-order-cell">
                    {onToggleExclude ? (
                      <Checkbox
                        checked={!excluded}
                        onChange={() => onToggleExclude(row.entry.id)}
                        label={t.excludeRowLabel}
                        hideLabel
                      />
                    ) : null}
                    <span className="mp-batch-order">{index + 1}</span>
                    <span className="mp-batch-order-actions">
                      {index > 0 ? (
                        <Button variant="ghost" size="sm" aria-label={t.moveItemUp}
                          onClick={() => onMove(row.entry.id, -1)}><Icon name="chevron-up" size={14} /></Button>
                      ) : null}
                      <Button variant="ghost" size="sm" aria-label={t.moveItemDown} disabled={index === rows.length - 1}
                        onClick={() => onMove(row.entry.id, 1)}><Icon name="chevron-down" size={14} /></Button>
                    </span>
                  </td>
                  <td role="gridcell" className="mp-batch-name mp-text-truncate" title={row.originalName}>
                    {diff ? (
                      <>
                        {diff.head}
                        {diff.removed ? <span className="mp-batch-diff-del">{diff.removed}</span> : null}
                        {diff.tail}
                      </>
                    ) : row.originalName}
                  </td>
                  <td
                    role="gridcell"
                    className="mp-batch-name mp-batch-name--editable mp-text-truncate"
                    title={onEditManualName && !excluded ? `${row.newName}（${t.doubleClickEditHint}）` : row.newName}
                    onDoubleClick={() => {
                      if (!onEditManualName || excluded) return;
                      setEditingId(row.entry.id);
                      setDraftName(row.newName);
                    }}
                  >
                    {isEditing ? (
                      <Input
                        className="mp-batch-inline-input"
                        value={draftName}
                        autoFocus
                        onChange={(event) => setDraftName(event.target.value)}
                        onBlur={() => commitEdit(row.entry.id)}
                        onKeyDown={(event) => {
                          if (event.key === "Enter") {
                            // Without this the dialog takes the same Enter as its yes and renames everything.
                            event.preventDefault();
                            commitEdit(row.entry.id);
                          } else if (event.key === "Escape") {
                            // Only the cell ends; the dialog keeps its rules.
                            event.stopPropagation();
                            setEditingId(null);
                          }
                        }}
                      />
                    ) : diff ? (
                      <>
                        {diff.head}
                        {diff.added ? <span className="mp-batch-diff-add">{diff.added}</span> : null}
                        {diff.tail}
                      </>
                    ) : row.newName}
                  </td>
                  <td role="gridcell" className="mp-batch-status-cell mp-text-truncate" title={status.text}>
                    <span>{status.text}</span>
                  </td>
                </tr>
              );
            })}
          </tbody>
        </table>
      </div>
    </section>
  );
}
