import { useEffect, useMemo, useState } from "react";
import { ConfirmDialog } from "./ConfirmDialog";
import { SpaceShortfallHint, useSpaceShortfall, type SpaceShortfallLabels } from "./SpaceNotice";
import { formatByteSize } from "../domain/format";

export interface BatchConfirmItem {
  id: string;
  name: string;
  sizeBytes: number | null;
}

export interface BatchConfirmDialogProps {
  open: boolean;
  title: string;
  cancelLabel: string;
  confirmLabel: string;
  removeLabel: string;
  countText: (count: number) => string;
  sizeUnknownText: (count: number) => string;
  items: readonly BatchConfirmItem[];
  /** CONS-R13: T4 destructive confirm (移到回收站 / 永久删除) as a danger-tint secondary, not solid red. */
  danger?: boolean;
  /** §2.5: visible click caller passes its trigger; keyboard/programmatic callers pass null. */
  originElement?: HTMLElement | null;
  /** SPC-B05: copy adds bytes, so its confirm carries the one shortfall line. */
  spaceLabels?: SpaceShortfallLabels;
  onClose: () => void;
  onConfirm: (remaining: readonly BatchConfirmItem[]) => void;
}

/**
 * Batch confirm (Figma 1136:111614): per-item × removal with live recompute of count and
 * total size; null sizes are counted honestly as unknown (DEC-119). Thin wrapper over
 * ConfirmDialog (R25), preserving the list-layout visuals.
 */
export function BatchConfirmDialog({
  open,
  title,
  cancelLabel,
  confirmLabel,
  removeLabel,
  countText,
  sizeUnknownText,
  items,
  danger = false,
  originElement,
  spaceLabels,
  onClose,
  onConfirm,
}: BatchConfirmDialogProps) {
  const [remaining, setRemaining] = useState<readonly BatchConfirmItem[]>(items);

  useEffect(() => {
    if (open) {
      setRemaining(items);
    }
  }, [open, items]);

  const totals = useMemo(() => {
    let knownTotal = 0;
    let unknown = 0;
    for (const item of remaining) {
      if (item.sizeBytes === null) {
        unknown += 1;
      } else {
        knownTotal += item.sizeBytes;
      }
    }
    const parts = [countText(remaining.length)];
    if (knownTotal > 0) {
      parts.push(formatByteSize(knownTotal, "file", ""));
    }
    if (unknown > 0) {
      parts.push(sizeUnknownText(unknown));
    }
    return { summary: parts.join(" · "), knownTotal, unknown };
  }, [remaining, countText, sizeUnknownText]);

  // SPC-B05: only a fully known sum can be compared with the free space.
  const shortfall = useSpaceShortfall(
    spaceLabels && totals.unknown === 0 ? totals.knownTotal : null,
  );

  return (
    <ConfirmDialog
      open={open}
      tier={danger ? "destructive" : "light"}
      title={title}
      summary={totals.summary}
      body={spaceLabels && shortfall
        ? <SpaceShortfallHint needBytes={totals.knownTotal} labels={spaceLabels} />
        : undefined}
      className={danger && items.length === 1 ? "mp-batch-confirm mp-batch-confirm--single-trash" : "mp-batch-confirm"}
      dismissOnMask
      originElement={originElement}
      onClose={onClose}
      items={remaining.map((item) => ({
        id: item.id,
        name: item.name,
        meta: item.sizeBytes === null ? "—" : formatByteSize(item.sizeBytes, "file", ""),
        removeLabel: `${removeLabel} ${item.name}`,
        onRemove: () => setRemaining((prev) => prev.filter((entry) => entry.id !== item.id)),
      }))}
      confirmLabel={confirmLabel}
      cancelLabel={cancelLabel}
      confirmDisabled={remaining.length === 0}
      onConfirm={() => onConfirm(remaining)}
    />
  );
}
