import type { ReactNode } from "react";

export interface PageHeaderProps {
  title: string;
  leading?: ReactNode;
  meta?: ReactNode;
  controls?: ReactNode;
  rightSlot?: ReactNode;
  className?: string;
  children?: ReactNode;
}

/** Shared title row for workspace pages. Page-specific controls stay in their owning feature. */
export function PageHeader({ title, leading, meta, controls, rightSlot, className = "", children }: PageHeaderProps) {
  return (
    <header className={`mp-content-header ${className}`.trim()}>
      <div className="mp-content-title-row">
        <div className="mp-content-title-group">
          {leading}
          <h1 className="mp-page-title" tabIndex={-1} title={title}>{title}</h1>
          {controls}
        </div>
        {rightSlot}
      </div>
      {meta ? <div className="mp-page-meta">{meta}</div> : null}
      {children}
    </header>
  );
}
