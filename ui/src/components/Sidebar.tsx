import { type ReactNode } from "react";
import { Icon, type IconName } from "./Icon";
import { NavIndicator, useNavIndicator } from "./NavIndicator";
import { NavigationItem } from "./NavigationItem";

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

export interface SidebarToolEntry {
  id: string;
  label: string;
  icon: IconName;
  onSelect: (origin: HTMLElement | null) => void;
}

export interface SidebarProps {
  brandName: string;
  brandLogoSrc: string;
  navAriaLabel: string;
  toolsAriaLabel?: string;
  items: SidebarNavEntry[];
  footerItems?: SidebarToolEntry[];
  storageQuota?: ReactNode;
  pinnedItems?: { id: string; name: string; onSelect: () => void; onRemove: () => void }[];
  badgeDescription?: (count: number) => string;
}

export function Sidebar({
  brandName,
  brandLogoSrc,
  navAriaLabel,
  toolsAriaLabel,
  items,
  footerItems,
  storageQuota,
  pinnedItems,
  badgeDescription,
}: SidebarProps) {
  const activeId = items.find((item) => item.active)?.id ?? null;
  const { listRef, indicatorRef } = useNavIndicator({ activeKey: activeId, itemCount: items.length, activeSelector: '[aria-current="page"]' });

  return (
    <aside className="mp-sidebar mp-glass" aria-label={navAriaLabel}>
      <div className="mp-brand-lockup">
        <span className="mp-sidebar-logo">
          <img src={brandLogoSrc} alt="" width={44} height={44} />
        </span>
        <p className="mp-brand-name">{brandName}</p>
      </div>
      <nav ref={listRef} className="mp-nav-list" aria-label={navAriaLabel}>
        <NavIndicator indicatorRef={indicatorRef} />
        {items.map((item) => (
          <NavigationItem
            key={item.id}
            label={item.label}
            subtitle={item.subtitle}
            icon={item.icon}
            active={item.active}
            badge={item.badge}
            badgeDescription={badgeDescription}
            onClick={item.onSelect}
          />
        ))}
      </nav>
      {pinnedItems?.length ? <section aria-label="已固定" className="mp-pinned-section">
        <h2>已固定</h2>
        {pinnedItems.map((pin) => <div key={pin.id} className="mp-pinned-item">
          <button type="button" className="mp-pinned-link" onClick={pin.onSelect}>{pin.name}</button>
          <button type="button" className="mp-pinned-remove" aria-label={`取消固定 ${pin.name}`} onClick={pin.onRemove}>×</button>
        </div>)}
      </section> : null}
      {storageQuota}
      {footerItems && footerItems.length > 0 ? (
        <div className="mp-sidebar-footer" role="group" aria-label={toolsAriaLabel}>
          {footerItems.map((item) => (
            <button
              key={item.id}
              type="button"
              className="mp-nav-item mp-sidebar-tool-item"
              aria-label={item.label}
              title={item.label}
              onClick={(event) => item.onSelect(event.currentTarget)}
            >
              <Icon name={item.icon} size={20} />
              <span className="mp-nav-label">{item.label}</span>
            </button>
          ))}
        </div>
      ) : null}
    </aside>
  );
}
