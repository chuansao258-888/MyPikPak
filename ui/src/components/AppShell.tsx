import { useEffect, useLayoutEffect, useRef, useState, type CSSProperties, type ReactNode } from "react";
import { Sidebar, type SidebarNavEntry, type SidebarToolEntry } from "./Sidebar";
import { Thumb } from "./Thumb";
import { Toolbar } from "./Toolbar";
import { PinnedHeaderSlotProvider, usePinnedHeaderController } from "./PinnedHeaderSlot";
import { DURATION, EASE, runInterruptibleAnimation } from "./motion";

function isHiddenInTree(element: HTMLElement): boolean {
  let node: HTMLElement | null = element;
  while (node) {
    if (node.hidden) return true;
    const style = window.getComputedStyle(node);
    if (style.display === "none" || style.visibility === "hidden") return true;
    node = node.parentElement;
  }
  return false;
}

export interface AppShellProps {
  wallpaperSrc: string;
  brandName: string;
  brandLogoSrc: string;
  navAriaLabel: string;
  toolsAriaLabel?: string;
  toolbarAriaLabel: string;
  navItems: SidebarNavEntry[];
  footerItems?: SidebarToolEntry[];
  storageQuota?: ReactNode;
  wallpaperStyle?: CSSProperties;
  onWallpaperError?: () => void;
  badgeDescription?: (count: number) => string;
  toolbarLeading?: ReactNode;
  toolbarTrailing?: ReactNode;
  /** Key identifying active directory/route for M-05 content-slot transition */
  transitionKey: string;
  transitionDirection?: "forward" | "back";
  children: ReactNode;
}

/**
 * Single product AppShell (DESIGN-UI-07 rule 2): owns wallpaper, Sidebar, Toolbar,
 * scroll container + FX-04 scroll edge, and Page Content Slot (with M-05 interruptible settle).
 */
export function AppShell({
  wallpaperSrc,
  brandName,
  brandLogoSrc,
  navAriaLabel,
  toolsAriaLabel,
  toolbarAriaLabel,
  navItems,
  footerItems,
  storageQuota,
  wallpaperStyle,
  onWallpaperError,
  badgeDescription,
  toolbarLeading,
  toolbarTrailing,
  transitionKey,
  transitionDirection = "forward",
  children,
}: AppShellProps) {
  const [scrolled, setScrolled] = useState(false);
  const scrollRef = useRef<HTMLDivElement>(null);
  const slotRef = useRef<HTMLDivElement>(null);
  const animRef = useRef<Animation | null>(null);
  const prevKeyRef = useRef<string>(transitionKey);
  const pinnedHeader = usePinnedHeaderController();

  // Start the page-switch entrance before first paint so frame 0 never flashes
  // at full opacity / x=0 before snapping to opacity:0 + translateX(8px) ("afterimage").
  useLayoutEffect(() => {
    if (prevKeyRef.current === transitionKey) {
      return;
    }
    prevKeyRef.current = transitionKey;
    setScrolled(false);
    // M-05: focus in a hidden or unmounted subtree hands over to the new page heading/primary region.
    const active = document.activeElement;
    const lost = !(active instanceof HTMLElement) || active === document.body
      || (slotRef.current?.contains(active) === true && isHiddenInTree(active));
    if (lost) {
      const page = slotRef.current;
      // A pinned title row lives in the shell slot, outside the page slot (UI-R62 A8).
      const candidates = [
        ...(page?.querySelectorAll<HTMLElement>("h1, [data-page-heading], [data-page-region]") ?? []),
        ...(pinnedHeader.value.host?.querySelectorAll<HTMLElement>("h1, [data-page-heading]") ?? []),
      ];
      const target = candidates.find((candidate) => !isHiddenInTree(candidate)) ?? page;
      if (target) {
        if (!target.hasAttribute("tabindex")) target.setAttribute("tabindex", "-1");
        target.focus({ preventScroll: true });
      }
    }

    runInterruptibleAnimation(
      slotRef.current,
      animRef,
      [{ opacity: 0, transform: `translateX(${transitionDirection === "back" ? -8 : 8}px)` }, { opacity: 1, transform: "translateX(0)" }],
      [{ opacity: 0 }, { opacity: 1 }],
      { duration: DURATION.fast, easing: EASE.standard },
    );
  }, [transitionDirection, transitionKey]);

  useEffect(() => {
    return () => {
      animRef.current?.cancel();
    };
  }, []);

  const handleScroll = () => {
    const top = scrollRef.current?.scrollTop ?? 0;
    setScrolled(top > 2);
  };

  return (
    <div className="mp-shell" style={wallpaperStyle}>
      <div className="mp-wallpaper" aria-hidden="true">
        <Thumb className="mp-thumb-contents" imgClassName="mp-wallpaper-img" src={wallpaperSrc} alt="" fade={false} loading="eager" style={{ opacity: undefined }} onError={() => onWallpaperError?.()} />
      </div>

      <div className="mp-shell-layout">
        <Sidebar
          brandName={brandName}
          brandLogoSrc={brandLogoSrc}
          navAriaLabel={navAriaLabel}
          toolsAriaLabel={toolsAriaLabel}
          items={navItems}
          footerItems={footerItems}
          storageQuota={storageQuota}
          badgeDescription={badgeDescription}
        />

        <div className="mp-main-col">
          <Toolbar
            ariaLabel={toolbarAriaLabel}
            leading={toolbarLeading}
            trailing={toolbarTrailing}
          />

          <PinnedHeaderSlotProvider value={pinnedHeader.value}>
            <div className={`mp-scroll-wrap${pinnedHeader.pinned ? " mp-scroll-wrap--pinned" : ""}`}>
              <div
                className={`mp-scroll-edge${scrolled ? " mp-scroll-edge--visible" : ""}`}
                data-testid="scroll-edge"
                aria-hidden="true"
              />
              <div className="mp-pinned-header-slot" data-testid="pinned-header-slot" ref={pinnedHeader.setHost} />
              <div
                ref={scrollRef}
                className="mp-content-scroll"
                data-testid="content-scroll"
                data-scrolled={scrolled ? "true" : "false"}
                onScroll={handleScroll}
              >
                <main ref={slotRef} className="mp-page-slot" tabIndex={-1} data-focus-sink>
                  {children}
                </main>
              </div>
            </div>
          </PinnedHeaderSlotProvider>
        </div>
      </div>
    </div>
  );
}
