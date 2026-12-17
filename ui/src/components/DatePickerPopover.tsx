import { useEffect, useRef, useState, type ReactNode } from "react";
import { Icon } from "./Icon";
import { IconButton } from "./IconButton";
import { DURATION, EASE, isReducedMotionActive, runInterruptibleAnimation } from "./motion";
import { formatDetailTime } from "../domain/format";

const DAY_MS = 86_400_000;
export function civilDay(date: Date): number {
  return Date.UTC(date.getFullYear(), date.getMonth(), date.getDate()) / DAY_MS;
}
export function dateLabel(day: number): string {
  return formatDetailTime(day * DAY_MS, { dateOnly: true, utc: true, style: "long" });
}

export interface DatePickerLabels {
  presetsAria: string;
  calendarAria: string;
  prevMonth: string;
  nextMonth: string;
  weekdays: readonly string[];
  hint: string;
  monthTitle: (year: number, month: number) => string;
}

export function DatePickerPopover({ firstDay, lastDay, value, onPick, onClose, presets, labels }: {
  firstDay: number; lastDay: number; value: number | null;
  onPick: (day: number) => void; onClose: () => void;
  presets: ReactNode;
  labels: DatePickerLabels;
}) {
  const popover = useRef<HTMLDivElement>(null);
  const motion = useRef<Animation | null>(null);
  const closing = useRef(false);
  const [month, setMonth] = useState(() => {
    const start = new Date((value ?? firstDay) * DAY_MS);
    return Date.UTC(start.getUTCFullYear(), start.getUTCMonth());
  });
  const date = new Date(month);
  const monthOffset = date.getUTCDay();
  const firstInMonth = month / DAY_MS;
  const previousMonth = Date.UTC(date.getUTCFullYear(), date.getUTCMonth() - 1);
  const nextMonth = Date.UTC(date.getUTCFullYear(), date.getUTCMonth() + 1);
  useEffect(() => {
    runInterruptibleAnimation(
      popover.current,
      motion,
      [{ opacity: 0, transform: "scale(0.96)" }, { opacity: 1, transform: "scale(1)" }],
      [{ opacity: 0 }, { opacity: 1 }],
      { duration: DURATION.fast, easing: EASE.standard },
    );
    return () => motion.current?.cancel();
  }, []);

  const requestClose = () => {
    if (closing.current) return;
    closing.current = true;
    const panel = popover.current;
    const exit = panel?.animate?.(
      isReducedMotionActive() ? [{ opacity: 1 }, { opacity: 0 }] : [{ opacity: 1 }, { opacity: 0 }],
      { duration: isReducedMotionActive() ? DURATION.reduced : DURATION.popoverExit, easing: EASE.standard, fill: "both" },
    );
    if (!exit) {
      onClose();
      return;
    }
    exit.finished.then(onClose).catch(() => undefined);
  };

  return <div ref={popover} className="mp-share-calendar-shell mp-glass"
    onKeyDown={(event) => {
      if (event.key !== "Escape") return;
      event.stopPropagation();
      requestClose();
    }}>
    <div className="mp-share-calendar-presets" role="group" aria-label={labels.presetsAria}
      onClick={(event) => { if ((event.target as HTMLElement).closest("button")) requestClose(); }}>{presets}</div>
    <div className="mp-share-calendar" role="group" aria-label={labels.calendarAria}>
    <div className="mp-share-month">
      <IconButton size="md" label={labels.prevMonth} disabled={firstInMonth <= firstDay}
        onClick={() => setMonth(previousMonth)}><Icon name="chevron-left" size={20} /></IconButton>
      <span aria-live="polite">{labels.monthTitle(date.getUTCFullYear(), date.getUTCMonth() + 1)}</span>
      <IconButton size="md" label={labels.nextMonth} disabled={nextMonth / DAY_MS > lastDay}
        onClick={() => setMonth(nextMonth)}><Icon name="chevron-right" size={20} /></IconButton>
    </div>
    <div className="mp-share-days">
      {labels.weekdays.map((day) => <span key={day}>{day}</span>)}
      {Array.from({ length: monthOffset }, (_, index) => <span key={`blank-${index}`} />)}
      {Array.from({ length: (nextMonth - month) / DAY_MS }, (_, index) => {
        const day = firstInMonth + index;
        return <button key={day} type="button" aria-label={dateLabel(day)} aria-pressed={day === value} data-today={day === firstDay}
          disabled={day < firstDay || day > lastDay} onClick={() => { onPick(day); requestClose(); }}>{index + 1}</button>;
      })}
      {Array.from({ length: (7 - new Date(nextMonth).getUTCDay()) % 7 }, (_, index) =>
        <span className="mp-share-next-month-day" key={index} aria-hidden="true">{index + 1}</span>)}
    </div>
    <p>{labels.hint}</p>
    </div>
  </div>;
}
