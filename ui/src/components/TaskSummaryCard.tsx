import type { ReactNode } from "react";
import { Icon, type IconName } from "./Icon";
import { ProgressBar } from "./ProgressBar";

export interface TaskSummaryCardProps {
  ariaLabel: string;
  /** Without a title only the note stands in the card. */
  title?: string;
  /** Before the title, e.g. the check of a finished job. */
  icon?: ReactNode;
  meta?: string;
  /** `value` null is a bar without a known end. */
  progress?: { value: number | null; label: string };
  actions?: ReactNode;
  /** One line under the rest: why the work waits, and what the user can do about it. */
  note?: { tone: "quiet" | "warn"; icon: IconName; text: string; action?: ReactNode };
  children?: ReactNode;
}

/** The card above a task list: what the whole job does, how far it is, and its buttons (LUP-B31, SCT-3). */
// reuse-ignore: NoticeCard is one message to close; this card stays above a list with progress and actions.
export function TaskSummaryCard({ ariaLabel, title, icon, meta, progress, actions, note, children }: TaskSummaryCardProps) {
  return (
    <section className="mp-glass-panel mp-task-summary" aria-label={ariaLabel}>
      {title !== undefined ? (
        <div className="mp-task-summary-top">
          <div className="mp-task-summary-main">
            <div className="mp-task-summary-head">
              <span className="mp-task-summary-title">
                {icon}
                <span className="mp-text-truncate" title={title}>{title}</span>
              </span>
              {meta ? <span className="mp-task-summary-meta">{meta}</span> : null}
            </div>
            {progress ? <ProgressBar value={progress.value} label={progress.label} /> : null}
          </div>
          {actions ? <div className="mp-task-summary-actions">{actions}</div> : null}
        </div>
      ) : null}
      {children}
      {note ? (
        <div className={`mp-task-summary-note mp-task-summary-note--${note.tone}`} role="status">
          <span className="mp-task-summary-note-text">
            <span className={`mp-task-summary-note-icon mp-task-summary-note-icon--${note.tone}`} aria-hidden="true">
              <Icon name={note.icon} size={14} />
            </span>
            <span>{note.text}</span>
          </span>
          {note.action}
        </div>
      ) : null}
    </section>
  );
}
