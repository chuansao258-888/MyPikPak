import type { ReactNode } from "react";
import { PinnedHeader } from "./PinnedHeaderSlot";

export interface PageHeaderProps {
  title: ReactNode;
  leading?: ReactNode;
  meta?: ReactNode;
  controls?: ReactNode;
  rightSlot?: ReactNode;
  className?: string;
  /** UI-R62 A8: the row renders in the shell's fixed slot above the scroller instead of in the page flow. */
  pinned?: boolean;
  children?: ReactNode;
}

/** Shared title row for workspace pages. Page-specific controls stay in their owning feature. */
export function PageHeader({ title, leading, meta, controls, rightSlot, className = "", pinned = false, children }: PageHeaderProps) {
  const titleText = typeof title === "string" ? title : "合集路径";
  const titleGroup = (
    <>
      <div className="mp-content-title-group">
        {leading}
        <h1 className="mp-page-title" tabIndex={-1} title={titleText}>{title}</h1>
        {controls}
      </div>
      {rightSlot}
    </>
  );
  const rest = (
    <>
      {meta ? <div className="mp-page-meta">{meta}</div> : null}
      {children}
    </>
  );
  if (pinned) {
    // The row belongs to the shell slot, not to the scroller, so the list can be clipped at its
    // lower edge (UI-R62 A8); the page keeps owning the row's state and controls.
    return (
      <>
        <PinnedHeader>{titleGroup}</PinnedHeader>
        <header className={`mp-content-header ${className}`.trim()}>{rest}</header>
      </>
    );
  }
  return (
    <header className={`mp-content-header ${className}`.trim()}>
      <div className="mp-content-title-row">{titleGroup}</div>
      {rest}
    </header>
  );
}
