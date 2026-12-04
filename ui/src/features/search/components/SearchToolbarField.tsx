import { useRef, type KeyboardEvent, type RefObject } from "react";
import { Icon, Input } from "../../../components";
import { zhCN } from "../../../locales/zh-CN";

export interface SearchToolbarFieldProps {
  value: string;
  active: boolean;
  inputRef?: RefObject<HTMLInputElement | null>;
  onChange(value: string): void;
  onActivate(): void;
  onSubmit(keyword: string): void;
  onClear(): void;
  onEscape(): void;
}

/**
 * 283:2060 · 搜索栏 (顶栏左侧热区): liquid-glass capsule in the toolbar —
 * icon + placeholder. Enter submits outside IME
 * composition; the whole area opens the in-place overlay.
 */
export function SearchToolbarField({
  value,
  active,
  inputRef,
  onChange,
  onActivate,
  onSubmit,
  onClear,
  onEscape,
}: SearchToolbarFieldProps) {
  const innerRef = useRef<HTMLInputElement>(null);
  const composing = useRef(false);
  const fieldRef = inputRef ?? innerRef;

  const handleKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    if (event.key === "Enter") {
      if (composing.current || event.nativeEvent.isComposing) return;
      event.preventDefault();
      const keyword = value.trim();
      if (keyword) onSubmit(keyword);
      return;
    }
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      fieldRef.current?.blur();
      onEscape();
    }
  };

  return (
    <div
      className="mp-search-field"
      data-active={active || undefined}
      onClick={(event) => {
        if ((event.target as HTMLElement).closest("button")) return;
        fieldRef.current?.focus();
        onActivate();
      }}
    >
      <Icon name="search" size={16} className="mp-search-field-icon" />
      <Input
        ref={fieldRef}
        className="mp-search-field-input"
        aria-label={zhCN.search.fieldAriaLabel}
        placeholder={zhCN.search.placeholder}
        value={value}
        autoComplete="off"
        spellCheck={false}
        onCompositionStart={() => { composing.current = true; }}
        onCompositionEnd={() => { composing.current = false; }}
        onChange={(event) => onChange(event.target.value)}
        onFocus={onActivate}
        onKeyDown={handleKeyDown}
      />
      {value ? (
        <button type="button" className="mp-search-field-clear" aria-label={zhCN.search.clearLabel} title={zhCN.search.clearLabel}
          // SRC-B13: clearing never opens the overlay; focus returns only when it was already open.
          onClick={(event) => { event.stopPropagation(); onClear(); if (active) fieldRef.current?.focus(); }}>
          <Icon name="x" size={14} />
        </button>
      ) : null}
    </div>
  );
}
