import type { ReactNode } from "react";
import { Icon, type IconName } from "../Icon";

/**
 * UI-46: the one place of a page-level state. Loading, empty and error stand in this box, which takes
 * the room below the title and the filters, so nothing jumps when one follows the other. The shared
 * states bring it along; a page only has to put them into an element that grows with the page.
 */
// reuse-ignore: place of the shared states; LoadingState, EmptyState and ErrorState are the entry points
export function PageState({ className = "", children }: { className?: string; children: ReactNode }) {
  return <div className={`mp-empty-region ${className}`.trim()}>{children}</div>;
}

export interface StateBlockProps {
  icon: IconName;
  title: string;
  description: string;
  action?: ReactNode;
}

/** What the empty and the error state put there: icon tile, title, one line of text, action. */
// reuse-ignore: common body of EmptyState and ErrorState; pages use those two
export function StateBlock({ icon, title, description, action }: StateBlockProps) {
  return (
    <div className="mp-empty-state">
      <div className="mp-empty-icon mp-glass">
        <Icon name={icon} size={28} />
      </div>
      <h2 className="mp-empty-title">{title}</h2>
      <p className="mp-empty-desc">{description}</p>
      {action ? <div className="mp-state-actions">{action}</div> : null}
    </div>
  );
}
