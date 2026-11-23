import { Icon, type IconName } from "./Icon";

export interface NavigationItemProps {
  label: string;
  subtitle?: string;
  icon: IconName;
  active?: boolean;
  onClick?: () => void;
}

/**
 * Navigation destination item (DESIGN-UI-07 rule 8: represents location & selection only).
 */
export function NavigationItem({ label, subtitle, icon, active = false, onClick }: NavigationItemProps) {
  return (
    <button
      type="button"
      className="mp-nav-item"
      aria-current={active ? "page" : undefined}
      aria-label={label}
      title={label}
      onClick={onClick}
    >
      <Icon name={icon} size={20} />
      <span className="mp-nav-label">
        {label}
        {subtitle ? <span className="mp-nav-sublabel">{subtitle}</span> : null}
      </span>
    </button>
  );
}
