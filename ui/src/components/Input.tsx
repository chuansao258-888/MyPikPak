import type { InputHTMLAttributes, Ref } from "react";

export interface InputProps extends InputHTMLAttributes<HTMLInputElement> {
  /** React 19 forwards `ref` through props spread (SearchToolbarField). */
  ref?: Ref<HTMLInputElement>;
}

export function Input({ className = "", ...rest }: InputProps) {
  return <input className={`mp-input ${className}`.trim()} {...rest} />;
}
