import { memo, type MouseEvent } from "react";
import { Button, Icon, IconButton, TaskRow } from "../../../components";
import { Truncate } from "../../../components/Truncate";
import type { LibraryWork, LibraryWriteOp } from "../../../domain/library";
import { zhCN } from "../../../locales/zh-CN";
import { libraryWorkLabel } from "../domain/workLabel";
import { additions, reason, rowFailed, scrapeResult } from "../components/scrapeResult";
import type { PreviewRow, ScrapeJobActions } from "../scrapeJob";
import type { ScrapePageItem } from "./useScrapeRows";

const text = zhCN.library.scrape;

export interface ScrapeTaskRowProps {
  folderId: string;
  kind: ScrapePageItem["kind"];
  row?: PreviewRow;
  op?: LibraryWriteOp;
  /** The name a list or the core knows; a row's own work stands in for it. */
  work?: LibraryWork;
  selected: boolean;
  overwrite: boolean;
  /** Rows that offer 重试 or 放弃 wait for the running retry or discard of a write. */
  busy: boolean;
  retrying: boolean;
  actions: ScrapeJobActions;
  itemRef: (element: HTMLElement | null) => void;
  onSelect: (folderId: string, additive: boolean) => void;
  onArrowNav: (folderId: string, direction: "next" | "prev") => void;
  onChoose: (folderId: string, anchor: HTMLElement) => void;
}

/** The focus stays on the row, whose button may be gone after the action. */
function stay(event: MouseEvent<HTMLElement>) {
  event.currentTarget.closest<HTMLElement>("[data-task-id]")?.focus({ preventScroll: true });
}

function present({ kind, row, op, overwrite, retrying }: ScrapeTaskRowProps): { status: string; result: string } {
  if (kind === "unfinished") {
    return { status: "failed", result: retrying && !op?.error ? text.writing : reason(op?.error ?? null, op?.step) };
  }
  if (kind === "waiting") return { status: "waiting", result: text.waitingWrite };
  if (kind === "writing") return { status: "writing", result: text.states.writing };
  if (kind === "written") return { status: "done", result: text.done };
  if (row!.skipped) return { status: "skipped", result: text.leftOut };
  const shown = scrapeResult(row!, overwrite);
  const choices = !row!.step && row!.outcome?.kind === "ambiguous" ? row!.outcome.value.length : 0;
  const result = choices
    ? text.versions(choices)
    : [shown.status, shown.javDbCover, shown.why, shown.hit && !row!.step ? additions(shown.hit, overwrite) : ""].filter(Boolean).join(" · ");
  return { status: shown.statusKey, result };
}

// reuse-ignore: fills TaskRow with one work of the look-up.
function ScrapeTaskRowView(props: ScrapeTaskRowProps) {
  const { folderId, kind, row, op, work, selected, busy, actions, itemRef, onSelect, onArrowNav, onChoose } = props;
  const known = work ?? row?.work;
  const detail = row?.detail;
  const code = detail?.code || known?.manualCode || known?.code || null;
  const title = detail?.title || known?.title || null;
  const name = code && title ? `${code} · ${title}` : title || libraryWorkLabel(known);
  const facts = detail ? [detail.performers.filter(Boolean).join("、"), detail.releaseDate].filter(Boolean).join(" · ") : "";
  const failed = kind === "lookup" && rowFailed(row!);
  const missing = failed || row?.outcome?.kind === "not_found";
  const { status, result } = present(props);
  let buttons = null;
  if (kind === "unfinished") {
    buttons = <>
      <Button size="sm" variant="ghost" pending={busy} onClick={(event) => { stay(event); void actions.retryOp(op!.opId); }}>{text.retry}</Button>
      <Button size="sm" variant="ghost" pending={busy} onClick={(event) => { stay(event); void actions.discardOp(op!.opId); }}>{text.discard}</Button>
    </>;
  } else if (kind === "lookup" && row!.skipped) {
    buttons = <Button size="sm" variant="ghost" onClick={(event) => { stay(event); actions.restore(folderId); }}>{text.restore}</Button>;
  } else if (failed) {
    buttons = <Button size="sm" variant="ghost" pending={busy} onClick={(event) => { stay(event); void actions.retryPreview([folderId]); }}>
      <Icon name="retry" size={14} /><span>{text.retry}</span>
    </Button>;
  } else if (kind === "lookup") {
    buttons = <>
      {row!.outcome?.kind === "ambiguous" ? (
        <IconButton size="sm" label={text.chooseVersion} disabled={row!.choosing} aria-haspopup="menu"
          onClick={(event) => onChoose(folderId, event.currentTarget)}><Icon name="chevron-down" size={16} /></IconButton>
      ) : null}
      <IconButton size="sm" label={text.leftOut} onClick={(event) => { stay(event); actions.leaveOut(folderId); }}><Icon name="x" size={16} /></IconButton>
    </>;
  }
  return (
    <TaskRow
      taskId={folderId}
      name={name}
      category="folder"
      metaText={facts || (missing ? text.noDetails : "")}
      state={status}
      selected={selected}
      selectItemLabel={zhCN.shell.components.selectItem}
      onSelect={onSelect}
      onArrowNav={onArrowNav}
      itemRef={itemRef}
      trailing={<Truncate lines={2} className="mp-scrape-page-result" text={result} />}
      actions={buttons}
    />
  );
}

/** One event renders only the rows whose own object changed. */
export const ScrapeTaskRow = memo(ScrapeTaskRowView);
