import type { ReactNode } from "react";

export function ShareTable({ headings, rows }: {
  headings: readonly string[];
  rows: readonly { id: string; cells: ReactNode[]; selected: boolean; onSelect: (origin: HTMLElement) => void }[];
}) {
  return <div className="mp-share-table-wrap">
    <table className="mp-share-table" aria-label="分享列表">
      <thead><tr>{headings.map((heading) => <th key={heading} scope="col">{heading}</th>)}</tr></thead>
      <tbody>{rows.map((row) => <tr key={row.id} data-selected={row.selected} onClick={(event) => row.onSelect(event.currentTarget)}>
        {row.cells.map((cell, index) => <td key={headings[index]}>{cell}</td>)}
      </tr>)}</tbody>
    </table>
  </div>;
}
