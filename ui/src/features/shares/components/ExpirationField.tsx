import { useId, useRef, useState } from "react";
import { Button } from "../../../components";
import { Select } from "../../../components/Select";
import { civilDay, dateLabel, DatePickerPopover } from "../../../components/DatePickerPopover";
import { shares } from "../../../locales/zh-CN/shares";
import { zhCN } from "../../../locales/zh-CN";
import type { CalendarDate, ShareExpiration, SharePresetDays } from "../state/types";

export interface ExpirationDraft { option: string; day: number | null }
export const permanentDraft: ExpirationDraft = { option: "forever", day: null };
const presets = [
  { value: "forever", label: shares.expiration.presets.forever }, { value: "7", label: shares.expiration.presets.days7 },
  { value: "14", label: shares.expiration.presets.days14 }, { value: "30", label: shares.expiration.presets.days30 },
];
const presetDays: Record<string, SharePresetDays> = {
  "7": "seven",
  "14": "fourteen",
  "30": "thirty",
};
const DAY_MS = 86_400_000;

function calendarDateFromDay(day: number): CalendarDate {
  const date = new Date(day * DAY_MS);
  return { year: date.getUTCFullYear(), month: date.getUTCMonth() + 1, day: date.getUTCDate() };
}

export function asExpiration(draft: ExpirationDraft, today: number): ShareExpiration | null {
  if (draft.option === "forever") return { kind: "forever" };
  const days = presetDays[draft.option];
  if (days) return { kind: "preset", days };
  if (draft.option === "custom") {
    if (draft.day === null || draft.day < today) return null;
    return { kind: "custom", date: calendarDateFromDay(draft.day) };
  }
  return null;
}

export function ExpirationField({ draft, today, onChange, current, hideLabel }: {
  draft: ExpirationDraft; today: number; onChange: (value: ExpirationDraft) => void; current?: string | null;
  hideLabel?: boolean;
}) {
  const id = useId();
  const trigger = useRef<HTMLDivElement>(null);
  const [open, setOpen] = useState(false);
  const closeCalendar = () => {
    setOpen(false);
    trigger.current?.querySelector<HTMLElement>("[role=\"combobox\"]")?.focus();
  };
  return <div className="mp-share-field">
    <label htmlFor={id} className={hideLabel ? "mp-sr-only" : undefined}>{shares.expiration.label}</label>
    <div className="mp-share-expiration" ref={trigger}>
      <Select id={id} value={draft.option} onChange={(option) => {
        onChange({ option, day: option === "custom" ? draft.day : null });
        setOpen(option === "custom");
      }}>
        {current !== undefined ? <option value="current">{current ?? "—"}</option> : null}
        {presets.map(({ value, label }) => <option key={value} value={value}>{label}</option>)}
        <option value="custom">{shares.expiration.custom}</option>
      </Select>
      {draft.option === "custom" && !open ? <Button variant="secondary" aria-expanded={false} onClick={() => setOpen(true)}>
        {draft.day === null ? shares.expiration.selectDate : dateLabel(draft.day)}
      </Button> : null}
      {open ? <DatePickerPopover labels={zhCN.shell.components.datePicker} firstDay={today} lastDay={today + 3650} value={draft.day} onClose={closeCalendar}
        presets={presets.map(({ value, label }) => <Button key={value} variant="ghost" size="sm"
          onClick={() => { onChange({ option: value, day: null }); }}>{label}</Button>)}
        onPick={(day) => { onChange({ option: "custom", day }); }} /> : null}
    </div>
  </div>;
}

export function todayDay(now?: () => Date) { return civilDay(now?.() ?? new Date()); }
