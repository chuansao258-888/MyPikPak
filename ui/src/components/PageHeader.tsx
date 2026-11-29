import type { ReactNode } from "react";

export interface PageHeaderProps {
  title: string;
  leading?: ReactNode;
  meta?: ReactNode;
  controls?: ReactNode;
  rightSlot?: ReactNode;
  className?: string;
  /** UI-R62 A: pins the title row under the floating toolbar for the whole page. */
  pinned?: boolean;
  children?: ReactNode;
}

/** Shared title row for workspace pages. Page-specific controls stay in their owning feature. */
export function PageHeader({ title, leading, meta, controls, rightSlot, className = "", pinned = false, children }: PageHeaderProps) {
  const titleRow = (
    <div className={pinned ? "mp-content-title-row mp-content-title-row--pinned" : "mp-content-title-row"}>
      <div className="mp-content-title-group">
        {leading}
        <h1 className="mp-page-title" tabIndex={-1} title={title}>{title}</h1>
        {controls}
      </div>
      {rightSlot}
    </div>
  );
  const rest = (
    <>
      {meta ? <div className="mp-page-meta">{meta}</div> : null}
      {children}
    </>
  );
  // A sticky box only travels inside its containing block: keeping the row inside the
  // header (which is only as tall as the crumbs) would unpin it after a few pixels, so
  // the pinned row becomes a sibling of the header box. content.css reclaims the row's
  // flow space, so nothing moves at scrollTop 0.
  if (pinned) {
    return (
      <>
        {titleRow}
        <header className={`mp-content-header mp-content-header--pinned ${className}`.trim()}>{rest}</header>
      </>
    );
  }
  return (
    <header className={`mp-content-header ${className}`.trim()}>
      {titleRow}
      {rest}
    </header>
  );
}
