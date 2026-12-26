import { useEffect, useRef, useState } from "react";
import { Button, Checkbox, Dialog, Icon, InlineNotice, SegmentedControl } from "../../../components";
import { useVirtualRows } from "../../../components/useVirtualRows";
import { zhCN } from "../../../locales/zh-CN";
import type { OrganizeRow } from "../../../domain/library";
import { organizeReasonText, organizeRowSummary, organizeRowTitle } from "./reasons";
import { OrganizeRunPanel } from "./OrganizeRunPanel";
import type { OrganizeModel } from "./useOrganize";
import "./organize.css";

const text = zhCN.library.organize;
const ROW_HEIGHT = 52;

type ListItem = { kind: "heading"; id: string; label: string } | { kind: "row"; id: string; row: OrganizeRow };

// reuse-ignore: one preview row composing the shared Checkbox, not a parallel control
function OrganizeRowItem({ row, checked, destinationPath, onToggle }: {
  row: OrganizeRow;
  checked: boolean;
  destinationPath: string;
  onToggle: (rowId: string) => void;
}) {
  const title = organizeRowTitle(row);
  const summary = organizeRowSummary(row, destinationPath);
  const tickable = row.decision !== "left_out" || row.reason === "same_number_different_name";
  return (
    <div className="mp-organize-row" role="listitem" data-row-id={row.rowId}>
      {tickable
        ? <Checkbox hideLabel label={text.rowSelect(title)} checked={checked} onChange={() => onToggle(row.rowId)} />
        : <span className="mp-organize-info" aria-hidden="true"><Icon name="info" size={14} /></span>}
      <div className="mp-organize-detail">
        <strong className="mp-organize-name mp-text-truncate" title={title}>{title}</strong>
        <span className="mp-organize-sub mp-text-truncate" title={summary}>{summary}</span>
      </div>
    </div>
  );
}

/** LIB-B34..B43: the preview the user reads before anything moves. Nothing
 *  starts before the button (or Enter as yes); the button names how many
 *  folders it moves. 1 600 groups scroll through the shared virtualization. */
// reuse-ignore: the organize preview composing Dialog/Checkbox/SegmentedControl/useVirtualRows; FolderPickerDialog picks one target
export function OrganizeDialog({ model }: { model: OrganizeModel }) {
  const [tab, setTab] = useState<"ready" | "leftOut">("ready");
  const listRef = useRef<HTMLDivElement>(null);
  const bodyRef = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (model.dialogOpen) setTab("ready");
  }, [model.dialogOpen]);

  const { groups, plan, ticks, destination } = model;
  const destinationPath = destination?.path ?? "";
  const items: ListItem[] = tab === "ready"
    ? groups.ready.map((row) => ({ kind: "row", id: row.rowId, row }))
    : [
        ...(groups.mismatch.length > 0 ? [{ kind: "heading", id: "mismatch", label: text.mismatchHeading } as ListItem] : []),
        ...groups.mismatch.map((row) => ({ kind: "row", id: row.rowId, row }) as ListItem),
        ...(groups.leftOut.length > 0 ? [{ kind: "heading", id: "left-out", label: text.leftOutHeading } as ListItem] : []),
        ...groups.leftOut.map((row) => ({ kind: "row", id: row.rowId, row }) as ListItem),
      ];
  const runMode = model.active || model.canContinueUndo;
  const virtual = useVirtualRows({
    itemCount: items.length,
    active: model.dialogOpen && model.planState === "ready" && !runMode,
    viewMode: "list",
    containerRef: listRef,
    listBodyRef: bodyRef,
    rowHeight: ROW_HEIGHT,
    scrollSelector: ".mp-organize-list",
  });
  const visible = items.slice(virtual.startIndex, virtual.endIndex + 1);
  const folderNames = model.folders.map((folder) => folder.name).join("、");
  const notices = plan?.notices ?? [];
  // LIB-B68: the preview reads the folders the index lacks; after an error its own notice has the button.
  const canReadAgain = model.planState !== "error" && notices.some((notice) => notice.reason === "incomplete_index");
  const metadataKept = plan?.metadataKept ?? [];

  return (
    <Dialog
      open={model.dialogOpen}
      labelledBy="organize-dialog-title"
      className="mp-organize-dialog"
      originElement={null}
      onClose={() => model.setDialogOpen(false)}
    >
      <header className="mp-dialog-header">
        <h2 id="organize-dialog-title">{text.title}</h2>
      </header>
      {runMode ? (
        <>
          <div className="mp-organize-run">
            <OrganizeRunPanel model={model} />
          </div>
          <footer className="mp-dialog-footer">
            <Button variant="secondary" data-dialog-cancel>{text.close}</Button>
          </footer>
        </>
      ) : (
        <>
          <div className="mp-organize-settings">
            <div className="mp-organize-line">
              <strong>{text.pickedFolders}</strong>
              <span className="mp-organize-value mp-text-truncate" title={folderNames}>{folderNames}</span>
              <Button variant="secondary" size="sm" onClick={() => model.setSourcePickerOpen(true)}>{text.change}</Button>
            </div>
            <div className="mp-organize-line">
              <strong>{text.destination}</strong>
              <span className="mp-organize-value mp-text-truncate" title={destination?.path ?? ""}>{destination?.path ?? text.planLoading}</span>
              <Button variant="secondary" size="sm" onClick={() => model.setDestinationPickerOpen(true)}>{text.change}</Button>
            </div>
            <div className="mp-organize-options">
              <Checkbox label={text.ownFoldersOption} checked={model.ownFolders} onChange={model.changeOwnFolders} />
              <Checkbox label={text.allTogetherOption} checked={model.allTogether} onChange={model.changeAllTogether} />
            </div>
            <SegmentedControl
              ariaLabel={text.segmentsAria}
              value={tab}
              onChange={setTab}
              options={[
                { value: "ready", label: text.segmentReady(plan?.ready ?? 0) },
                { value: "leftOut", label: text.segmentLeftOut(plan?.leftOut ?? 0) },
              ]}
            />
            {model.canResume && <InlineNotice tone="info" message={text.replacingStoppedNotice} />}
            {notices.length > 0 && (
              <InlineNotice tone="info" message={notices.map((notice) => text.noticeLine(notice.name, organizeReasonText(notice.reason))).join("；")}
                action={canReadAgain ? <Button variant="secondary" size="sm" disabled={model.planState === "loading"} onClick={model.retryPlan}>{text.retry}</Button> : undefined} />
            )}
            {metadataKept.length > 0 && <InlineNotice tone="info" message={text.metadataKept(metadataKept.length)} />}
            {model.dialogError && (
              <InlineNotice tone="error" message={model.dialogError}
                action={model.planState === "error" ? <Button variant="secondary" size="sm" onClick={model.retryPlan}>{text.retry}</Button> : undefined} />
            )}
          </div>
          <div ref={listRef} className="mp-organize-list" role="list" aria-label={text.title}>
            {model.planState === "loading" && <p className="mp-organize-status" role="status">{text.planLoading}</p>}
            {model.planState === "ready" && items.length === 0 && (
              <p className="mp-organize-status">{tab === "ready" ? text.emptyReady : text.emptyLeftOut}</p>
            )}
            {model.planState === "ready" && items.length > 0 && (
              <div ref={bodyRef} style={virtual.spacerStyle}>
                {visible.map((item) => item.kind === "heading"
                  ? <div key={item.id} role="listitem"><h3 className="mp-organize-heading">{item.label}</h3></div>
                  : <OrganizeRowItem key={item.id} row={item.row} checked={ticks.has(item.row.rowId)}
                      destinationPath={destinationPath} onToggle={model.toggleRow} />)}
              </div>
            )}
          </div>
          <footer className="mp-dialog-footer">
            <span className="mp-organize-footer-note">{text.footerNote}</span>
            <Button variant="secondary" data-dialog-cancel>{zhCN.library.cancel}</Button>
            <Button variant="primary" data-dialog-confirm
              pending={model.starting}
              disabled={model.planState !== "ready" || !model.planComplete || model.selectedCount === 0}
              onClick={() => void model.start()}>
              {text.start(model.selectedCount)}
            </Button>
          </footer>
        </>
      )}
    </Dialog>
  );
}
