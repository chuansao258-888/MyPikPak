import { useId } from "react";
import { Button } from "./Button";
import { Input } from "./Input";

export interface FormFieldProps {
  label: string;
  value: string;
  onChange: (value: string) => void;
  error?: string | null;
  suggestion?: { label: string; onClick: () => void } | null;
  autoFocus?: boolean;
}

export function FormField({ label, value, onChange, error, suggestion, autoFocus }: FormFieldProps) {
  const id = useId();
  return (
    <div className="mp-form-field">
      <label className="mp-form-field-label" htmlFor={id}>{label}</label>
      <Input
        id={id}
        value={value}
        autoFocus={autoFocus}
        aria-invalid={error ? true : undefined}
        aria-describedby={error ? `${id}-error` : undefined}
        onChange={(event) => onChange(event.currentTarget.value)}
      />
      {error ? <p className="mp-form-field-error" id={`${id}-error`} role="alert">{error}</p> : null}
      {suggestion ? (
        <Button variant="ghost" size="sm" type="button" onClick={suggestion.onClick}>
          {suggestion.label}
        </Button>
      ) : null}
    </div>
  );
}
