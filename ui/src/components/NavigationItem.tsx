import { Icon, type IconName } from "./Icon";

export interface NavigationItemProps {
  label: string;
  subtitle?: string;
  icon: IconName;
  active?: boolean;
  onClick?: () => void;
  badge?: number;
  badgeDescription?: (count: number) => string;
}

/**
 * Navigation destination item (DESIGN-UI-07 rule 8: represents location & selection only).
 */
export function NavigationItem({ label, subtitle, icon, active = false, onClick, badge, badgeDescription }: NavigationItemProps) {
  const count = badge && badge > 0 ? badge : 0;
  return (
    <button
      type="button"
      className="mp-nav-item"
      aria-current={active ? "page" : undefined}
      aria-label={label}
      aria-description={count > 0 && badgeDescription ? badgeDescription(count) : undefined}
      title={label}
      onClick={onClick}
    >
      <Icon name={icon} size={20} />
      <span className="mp-nav-label">
        {label}
        {subtitle ? <span className="mp-nav-sublabel">{subtitle}</span> : null}
      </span>
      {count > 0 ? (
        <span className="mp-nav-badge" aria-hidden="true">{count > 99 ? "99+" : count}</span>
      ) : null}
    </button>
  );
}
