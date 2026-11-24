import { useId, useRef, useState } from "react";
import { Button } from "../../../components";
import { Select } from "../../../components/Select";
import { civilDay, dateLabel, DatePickerPopover } from "../../../components/DatePickerPopover";
import type { ShareExpiration } from "../state/types";

export interface ExpirationDraft { option: string; day: number | null }
export const permanentDraft: ExpirationDraft = { option: "forever", day: null };
const presets = [
  { value: "forever", label: "永久有效" }, { value: "7", label: "7天" },
  { value: "14", label: "14天" }, { value: "30", label: "30天" },
];

export function asExpiration(draft: ExpirationDraft, today: number): ShareExpiration | null {
  if (draft.option === "forever") return { kind: "forever" };
  const days = draft.option === "custom" ? (draft.day === null ? 0 : draft.day - today + 1) : Number(draft.option);
  return Number.isInteger(days) && days >= 1 && days <= 365 ? { kind: "days", days } : null;
}

export function ExpirationField({ draft, today, onChange, current }: {
  draft: ExpirationDraft; today: number; onChange: (value: ExpirationDraft) => void; current?: string | null;
}) {
  const id = useId();
  const trigger = useRef<HTMLDivElement>(null);
  const [open, setOpen] = useState(false);
  const closeCalendar = () => {
    setOpen(false);
    trigger.current?.querySelector<HTMLElement>("[role=\"combobox\"]")?.focus();
  };
  return <div className="mp-share-field">
    <label htmlFor={id}>有效期</label>
    <div className="mp-share-expiration" ref={trigger}>
      <Select id={id} value={draft.option} onChange={(option) => {
        onChange({ option, day: option === "custom" ? draft.day : null });
        setOpen(option === "custom");
      }}>
        {current !== undefined ? <option value="current">{current ?? "—"}</option> : null}
        {presets.map(({ value, label }) => <option key={value} value={value}>{label}</option>)}
        <option value="custom">自定义日期</option>
      </Select>
      {draft.option === "custom" && !open ? <Button variant="secondary" aria-expanded={false} onClick={() => setOpen(true)}>
        {draft.day === null ? "选择日期" : dateLabel(draft.day)}
      </Button> : null}
      {open ? <DatePickerPopover firstDay={today} lastDay={today + 364} value={draft.day} onClose={closeCalendar}
        presets={presets.map(({ value, label }) => <Button key={value} variant="ghost" size="sm"
          onClick={() => { onChange({ option: value, day: null }); closeCalendar(); }}>{label}</Button>)}
        onPick={(day) => { onChange({ option: "custom", day }); closeCalendar(); }} /> : null}
    </div>
  </div>;
}

export function todayDay(now?: () => Date) { return civilDay(now?.() ?? new Date()); }
