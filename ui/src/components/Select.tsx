import type { ReactNode } from "react";

export function Select({ id, value, onChange, children }: {
  id: string;
  value: string;
  onChange: (value: string) => void;
  children: ReactNode;
}) {
  return <select className="mp-share-select" id={id} value={value} onChange={(event) => onChange(event.target.value)}>
    {children}
  </select>;
}
