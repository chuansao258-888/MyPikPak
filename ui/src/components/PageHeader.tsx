import type { ReactNode } from "react";
import { PinnedHeader } from "./PinnedHeaderSlot";

export interface PageHeaderProps {
  title: ReactNode;
  leading?: ReactNode;
  meta?: ReactNode;
  metaState?: "ready" | "loading" | "failed";
  tools?: ReactNode;
  filters?: ReactNode;
  controls?: ReactNode;
  /** "start": the controls follow the title, and the tools keep the trailing edge. */
  controlsPlacement?: "start" | "end";
  rightSlot?: ReactNode;
  className?: string;
  /** Accessible name for the title when the visible title is not a plain string. */
  ariaLabel?: string;
  /** UI-R62 A8: the row renders in the shell's fixed slot above the scroller instead of in the page flow. */
  pinned?: boolean;
  children?: ReactNode;
}

/** Shared title row for workspace pages. Page-specific controls stay in their owning feature. */
export function PageHeader({ title, ariaLabel, leading, meta, metaState = "ready", tools, filters, controls, controlsPlacement = "end", rightSlot, className = "", pinned = false, children }: PageHeaderProps) {
  const titleText = ariaLabel ?? (typeof title === "string" ? title : undefined);
  const trailing = controls || tools
    ? <div className={`mp-page-header-trailing${controlsPlacement === "start" ? " mp-page-header-trailing--start" : ""}`}>{controls}{tools}</div>
    : null;
  const titleGroup = (
    <>
      <div className="mp-content-title-group">
        {leading}
        <h1 className="mp-page-title mp-text-truncate" tabIndex={-1} aria-label={titleText} title={titleText}>{title}</h1>
        {trailing}
      </div>
      {rightSlot}
    </>
  );
  const rest = (
    <>
      {meta && metaState === "ready" ? <div className="mp-page-meta">{meta}</div> : null}
      {children}
      {filters ? <div className="mp-page-filters">{filters}</div> : null}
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
