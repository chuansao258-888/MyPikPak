import type { ReactNode } from "react";

export interface ToolbarProps {
  ariaLabel: string;
  leading?: ReactNode;
  trailing?: ReactNode;
}

export function Toolbar({ ariaLabel, leading, trailing }: ToolbarProps) {
  return (
    <header className="mp-toolbar mp-glass" aria-label={ariaLabel}>
      <div className="mp-toolbar-leading">{leading}</div>
      {trailing}
    </header>
  );
}
