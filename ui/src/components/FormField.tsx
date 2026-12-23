import { useId, type KeyboardEventHandler } from "react";
import { Button } from "./Button";
import { Input } from "./Input";
import { NoticeCard } from "./NoticeCard";
import { Truncate } from "./Truncate";

export interface FormFieldProps {
  label: string;
  value: string;
  onChange: (value: string) => void;
  onKeyDown?: KeyboardEventHandler<HTMLInputElement>;
  error?: string | null;
  suggestion?: { label: string; onClick: () => void } | null;
  autoFocus?: boolean;
  type?: "text" | "password";
}

export function FormField({ label, value, onChange, onKeyDown, error, suggestion, autoFocus, type }: FormFieldProps) {
  const id = useId();
  return (
    <div className="mp-form-field">
      <label className="mp-form-field-label" htmlFor={id}>{label}</label>
      <Input
        id={id}
        type={type}
        value={value}
        autoFocus={autoFocus}
        aria-invalid={error ? true : undefined}
        aria-describedby={error ? `${id}-error` : undefined}
        onChange={(event) => onChange(event.currentTarget.value)}
        onKeyDown={onKeyDown}
      />
      {error ? <NoticeCard className="mp-form-field-error" id={`${id}-error`} tone="error" message={error} /> : null}
      {suggestion ? (
        <Button variant="ghost" size="sm" type="button" onClick={suggestion.onClick}>
          <Truncate text={suggestion.label} />
        </Button>
      ) : null}
    </div>
  );
}
