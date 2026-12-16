import type { KeyboardEvent, ReactNode, Ref } from "react";

export interface SegmentedControlOption<Value extends string> {
  value: Value;
  label: ReactNode;
  disabled?: boolean;
  className?: string;
}

export interface SegmentedControlTabs<Value extends string> {
  tabId: (value: Value) => string;
  panelId: (value: Value) => string;
  onKeyDown?: (event: KeyboardEvent<HTMLDivElement>) => void;
  itemRef?: (value: Value, index: number) => Ref<HTMLButtonElement> | undefined;
}

export interface SegmentedControlProps<Value extends string> {
  options: readonly SegmentedControlOption<Value>[];
  value: Value;
  onChange: (value: Value) => void;
  ariaLabel: string;
  /** CONS-R16: "md" is the 36 px / 13 px toolbar scale; "sm" is the 30 px compact scale. */
  size?: "md" | "sm";
  /** Optional tablist semantics for tabbed panels. */
  tabs?: SegmentedControlTabs<Value>;
  className?: string;
}

/**
 * Mutually exclusive text segments. Toggle-button group semantics (role=group +
 * aria-pressed) keep every segment Tab-reachable, matching the old queue switch.
 */
export function SegmentedControl<Value extends string>({
  options, value, onChange, ariaLabel, size = "md", tabs, className,
}: SegmentedControlProps<Value>) {
  const classes = [
    "mp-segmented",
    size === "sm" ? "mp-segmented--sm" : "",
    tabs ? "mp-segmented--tabs" : "",
    className ?? "",
  ].filter(Boolean).join(" ");
  return (
    <div className={classes}
      role={tabs ? "tablist" : "group"}
      aria-label={ariaLabel}
      onKeyDown={tabs?.onKeyDown}>
      {options.map((option, index) => {
        const optionClass = `mp-segmented-item${option.className ? ` ${option.className}` : ""}`;
        if (tabs) {
          return (
            <button key={option.value} ref={tabs.itemRef?.(option.value, index)} type="button"
              id={tabs.tabId(option.value)} role="tab"
              className={optionClass}
              aria-selected={value === option.value}
              aria-controls={tabs.panelId(option.value)}
              tabIndex={value === option.value ? 0 : -1}
              disabled={option.disabled}
              onClick={() => onChange(option.value)}>
              {option.label}
            </button>
          );
        }
        return (
          <button key={option.value} type="button" className={optionClass}
            aria-pressed={value === option.value} disabled={option.disabled}
            onClick={() => onChange(option.value)}>
            {option.label}
          </button>
        );
      })}
    </div>
  );
}
