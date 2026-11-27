import type { ReactNode } from "react";
import { Icon, type IconName } from "./Icon";

export interface EmptyStateProps {
  icon: IconName;
  title: string;
  description: string;
  action?: ReactNode;
}

export function EmptyState({ icon, title, description, action }: EmptyStateProps) {
  return (
    <div className="mp-empty-region">
      <div className="mp-empty-state">
        <div className="mp-empty-icon mp-glass">
          <Icon name={icon} size={28} />
        </div>
        <h2 className="mp-empty-title">{title}</h2>
        <p className="mp-empty-desc">{description}</p>
        {action ? <div>{action}</div> : null}
      </div>
    </div>
  );
}
