import { useId } from "react";
import { Button } from "./Button";
import { Input } from "./Input";
import { NoticeCard } from "./NoticeCard";

export interface FormFieldProps {
  label: string;
  value: string;
  onChange: (value: string) => void;
  error?: string | null;
  suggestion?: { label: string; onClick: () => void } | null;
  autoFocus?: boolean;
  type?: "text" | "password";
}

export function FormField({ label, value, onChange, error, suggestion, autoFocus, type }: FormFieldProps) {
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
      />
      {error ? <NoticeCard className="mp-form-field-error" id={`${id}-error`} tone="error" message={error} /> : null}
      {suggestion ? (
        <Button variant="ghost" size="sm" type="button" onClick={suggestion.onClick}>
          {suggestion.label}
        </Button>
      ) : null}
    </div>
  );
}

export function Toggle({ checked, onChange, labelledBy, className }: {
  checked: boolean;
  onChange: (checked: boolean) => void;
  labelledBy: string;
  className?: string;
}) {
  return <button type="button" className={className} role="switch" aria-labelledby={labelledBy}
    aria-checked={checked} onClick={() => onChange(!checked)} />;
}
