import type { MouseEvent, ReactNode } from "react";

export interface ShareTableColumn {
  heading: string;
  align: "start" | "center" | "end";
  width?: number;
  numeric?: boolean;
  padEnd?: number;
  compactHidden?: boolean;
  /** SHR-UI-R6: a leading control (select-all circle) rendered before the heading text. */
  header?: ReactNode;
}

function columnClassName(column: ShareTableColumn, base = "") {
  return `${base} mp-share-table-align--${column.align}${column.numeric ? " mp-share-table-numeric" : ""}${column.padEnd ? " mp-share-table-pad-end" : ""}${column.compactHidden ? " mp-share-table-col--compact-hidden" : ""}`.trim();
}

export function ShareTable({ columns, rows }: {
  columns: readonly ShareTableColumn[];
  rows: readonly {
    id: string;
    cells: ReactNode[];
    selected: boolean;
    onSelect: (event: MouseEvent<HTMLTableRowElement>) => void;
  }[];
}) {
  return <div className="mp-share-table-wrap">
    <table className="mp-share-table" aria-label="分享列表">
      <colgroup>
        {columns.map((column) => <col key={column.heading} className={column.compactHidden ? "mp-share-table-col--compact-hidden" : undefined} style={column.width ? { width: column.width } : undefined} />)}
      </colgroup>
      <thead><tr>{columns.map((column) => <th key={column.heading} scope="col" className={columnClassName(column)}>
        {column.header}
        {column.heading || <span className="mp-sr-only">操作</span>}
      </th>)}</tr></thead>
      <tbody>{rows.map((row) => <tr key={row.id} data-selected={row.selected} onClick={row.onSelect}>
        {row.cells.map((cell, index) => {
          const column = columns[index]!;
          return <td key={column.heading || "actions"} className={columnClassName(column)}>{cell}</td>;
        })}
      </tr>)}</tbody>
    </table>
  </div>;
}
