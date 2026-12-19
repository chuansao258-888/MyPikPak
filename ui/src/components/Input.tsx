import type { InputHTMLAttributes, Ref, TextareaHTMLAttributes } from "react";

export interface InputProps extends InputHTMLAttributes<HTMLInputElement> {
  /** React 19 forwards `ref` through props spread (SearchToolbarField). */
  ref?: Ref<HTMLInputElement>;
  /** Shared control variant; `embedded` drops the input chrome inside a boxed shell (CONS-R16). */
  variant?: "plain" | "embedded";
}

export function Input({ variant = "plain", className = "", ...rest }: InputProps) {
  return <input className={`mp-input ${variant === "embedded" ? "mp-input--embedded " : ""}${className}`.trim()} {...rest} />;
}

export interface TextareaProps extends TextareaHTMLAttributes<HTMLTextAreaElement> {
  /** React 19 forwards `ref` through props, as in `Input`. */
  ref?: Ref<HTMLTextAreaElement>;
}

/** CONS-R16 / W4-A-1 (2026-12-19): the shared multiline input; owns the .mp-input surface like `Input`. */
export function Textarea({ className = "", ...rest }: TextareaProps) {
  return <textarea className={`mp-input${className ? ` ${className}` : ""}`} {...rest} />;
}
