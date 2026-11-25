import { useLayoutEffect, useRef } from "react";
import { Icon, type IconName } from "./Icon";
import { NavigationItem } from "./NavigationItem";
import { INDICATOR_DURATION_MS, isReducedMotionActive, SPRING_INDICATOR_EASING } from "./motion";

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
  badgeDescription?: (count: number) => string;
}

export function Sidebar({
  brandName,
  brandLogoSrc,
  navAriaLabel,
  toolsAriaLabel,
  items,
  footerItems,
  badgeDescription,
}: SidebarProps) {
  const listRef = useRef<HTMLElement>(null);
  const indicatorRef = useRef<HTMLSpanElement>(null);
  const lastTop = useRef<number | null>(null);
  const activeId = items.find((item) => item.active)?.id ?? null;

  // M-04: one shared selection plate slides between items (decorative; aria-current stays on the item).
  useLayoutEffect(() => {
    const list = listRef.current;
    const plate = indicatorRef.current;
    if (!list || !plate) return;
    const active = list.querySelector<HTMLElement>('.mp-nav-item[aria-current="page"]');
    if (!active) {
      plate.style.opacity = "0";
      lastTop.current = null;
      return;
    }
    const top = active.offsetTop;
    plate.style.opacity = "1";
    plate.style.height = `${active.offsetHeight}px`;
    plate.style.transform = `translateY(${top}px)`;
    const from = lastTop.current;
    lastTop.current = top;
    if (from === null || from === top || isReducedMotionActive()) return;
    plate.animate?.(
      [{ transform: `translateY(${from}px)` }, { transform: `translateY(${top}px)` }],
      { duration: INDICATOR_DURATION_MS, easing: SPRING_INDICATOR_EASING },
    );
  }, [activeId, items.length]);

  return (
    <aside className="mp-sidebar mp-glass" aria-label={navAriaLabel}>
      <div className="mp-brand-lockup">
        <span className="mp-sidebar-logo">
          <img src={brandLogoSrc} alt="" width={44} height={44} />
        </span>
        <p className="mp-brand-name">{brandName}</p>
      </div>
      <nav ref={listRef} className="mp-nav-list" aria-label={navAriaLabel}>
        <span ref={indicatorRef} className="mp-nav-indicator" aria-hidden="true" />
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
