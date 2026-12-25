import { type ReactNode } from "react";
import { Icon, type IconName } from "./Icon";
import { useKeyHint, type KeyBinding } from "./shortcuts";
import { Thumb } from "./Thumb";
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
  /** KBD-5: named in the tooltip and `aria-keyshortcuts`. */
  shortcut?: KeyBinding;
}

export interface SidebarProps {
  brandName: string;
  brandLogoSrc: string;
  navAriaLabel: string;
  toolsAriaLabel?: string;
  items: SidebarNavEntry[];
  footerItems?: SidebarToolEntry[];
  storageQuota?: ReactNode;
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
  badgeDescription,
}: SidebarProps) {
  const keyHint = useKeyHint();
  const activeId = items.find((item) => item.active)?.id ?? null;
  const { listRef, indicatorRef } = useNavIndicator({ activeKey: activeId, itemCount: items.length, activeSelector: '[aria-current="page"]' });

  return (
    <aside className="mp-sidebar mp-glass" aria-label={navAriaLabel}>
      <div className="mp-brand-lockup">
        <span className="mp-sidebar-logo">
          <Thumb className="mp-thumb-contents" src={brandLogoSrc} alt="" fade={false} loading="eager" style={{ opacity: undefined }} />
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
      {storageQuota}
      {footerItems && footerItems.length > 0 ? (
        <div className="mp-sidebar-footer" role="group" aria-label={toolsAriaLabel}>
          {footerItems.map((item) => (
            <button
              key={item.id}
              type="button"
              className="mp-nav-item mp-sidebar-tool-item"
              data-tool-id={item.id}
              aria-label={item.label}
              title={item.label}
              {...(item.shortcut ? keyHint(item.label, item.shortcut) : null)}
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
