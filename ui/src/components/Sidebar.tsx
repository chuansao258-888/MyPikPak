import { NavigationItem } from "./NavigationItem";
import type { IconName } from "./Icon";

export interface SidebarNavEntry {
  id: string;
  label: string;
  subtitle?: string;
  icon: IconName;
  active: boolean;
  onSelect: () => void;
  /** §9 T1 in-place count (e.g. active local transfers); hidden when 0/undefined. */
  badge?: number;
}

export interface SidebarProps {
  brandName: string;
  brandLogoSrc: string;
  navAriaLabel: string;
  items: SidebarNavEntry[];
}

export function Sidebar({ brandName, brandLogoSrc, navAriaLabel, items }: SidebarProps) {
  return (
    <aside className="mp-sidebar mp-glass" aria-label={navAriaLabel}>
      <div className="mp-brand-lockup">
        <span className="mp-sidebar-logo">
          <img src={brandLogoSrc} alt="" width={44} height={44} />
        </span>
        <p className="mp-brand-name">{brandName}</p>
      </div>
      <nav className="mp-nav-list" aria-label={navAriaLabel}>
        {items.map((item) => (
          <NavigationItem
            key={item.id}
            label={item.label}
            subtitle={item.subtitle}
            icon={item.icon}
            active={item.active}
            badge={item.badge}
            onClick={item.onSelect}
          />
        ))}
      </nav>
    </aside>
  );
}
