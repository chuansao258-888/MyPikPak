import type { InputHTMLAttributes, Ref } from "react";

export interface InputProps extends InputHTMLAttributes<HTMLInputElement> {
  /** React 19 forwards `ref` through props spread (SearchToolbarField). */
  ref?: Ref<HTMLInputElement>;
  /** Shared control variant; `embedded` drops the input chrome inside a boxed shell (CONS-R16). */
  variant?: "plain" | "embedded";
}

export function Input({ variant = "plain", className = "", ...rest }: InputProps) {
  return <input className={`mp-input ${variant === "embedded" ? "mp-input--embedded " : ""}${className}`.trim()} {...rest} />;
}
