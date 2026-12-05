import { Button, Icon } from "../../../components";
import { zhCN } from "../../../locales/zh-CN";
import type { ValidatedRow } from "../domain/validate";

interface PreviewTableProps {
  rows: readonly ValidatedRow[];
  onMove(entryId: string, direction: -1 | 1): void;
  onReorder(fromIndex: number, toIndex: number): void;
}

const t = zhCN.batchRename;

function statusLabel(row: ValidatedRow): { text: string; tone: "ok" | "error" | "muted" | "warn" } {
  if (row.status === "unchanged") return { text: t.statusUnchanged, tone: "muted" };
  if (row.status === "error") return { text: `${t.statusError}：${row.error ?? ""}`, tone: "error" };
  if (row.warning) return { text: `${t.statusReady} · ${row.warning}`, tone: "warn" };
  return { text: t.statusReady, tone: "ok" };
}

/** BRN-04/BRN-09: read-only preview grid; order is the numbering order. */
export function PreviewTable({ rows, onMove, onReorder }: PreviewTableProps) {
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
              const status = statusLabel(row);
              return (
                <tr key={row.entry.id} role="row" draggable={row.status !== "unchanged"}
                  className={`mp-batch-row mp-batch-row--${status.tone}`}
                  onDragStart={(event) => event.dataTransfer.setData("text/plain", String(index))}
                  onDragOver={(event) => event.preventDefault()}
                  onDrop={(event) => {
                    event.preventDefault();
                    const from = Number(event.dataTransfer.getData("text/plain"));
                    if (Number.isInteger(from)) onReorder(from, index);
                  }}>
                  <td role="gridcell" className="mp-batch-order-cell">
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
                  <td role="gridcell" className="mp-batch-name" title={row.originalName}>{row.originalName}</td>
                  <td role="gridcell" className="mp-batch-name" title={row.newName}>{row.newName}</td>
                  <td role="gridcell" className="mp-batch-status-cell">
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
