import { useEffect, useRef, useState, type ReactNode } from "react";
import { Sidebar, type SidebarNavEntry } from "./Sidebar";
import { Toolbar } from "./Toolbar";
import { runInterruptibleAnimation, SPRING_BOUNCY_EASING } from "./motion";

export interface AppShellProps {
  wallpaperSrc: string;
  brandName: string;
  brandLogoSrc: string;
  navAriaLabel: string;
  toolbarAriaLabel: string;
  navItems: SidebarNavEntry[];
  toolbarLeading?: ReactNode;
  toolbarTrailing?: ReactNode;
  /** Key identifying active directory/route for M-05 content-slot transition */
  transitionKey: string;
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
  toolbarAriaLabel,
  navItems,
  toolbarLeading,
  toolbarTrailing,
  transitionKey,
  children,
}: AppShellProps) {
  const [scrolled, setScrolled] = useState(false);
  const scrollRef = useRef<HTMLDivElement>(null);
  const slotRef = useRef<HTMLDivElement>(null);
  const animRef = useRef<Animation | null>(null);
  const prevKeyRef = useRef<string>(transitionKey);

  useEffect(() => {
    if (prevKeyRef.current === transitionKey) {
      return;
    }
    prevKeyRef.current = transitionKey;
    if (scrollRef.current) {
      scrollRef.current.scrollTop = 0;
    }
    setScrolled(false);

    runInterruptibleAnimation(
      slotRef.current,
      animRef,
      [
        { opacity: 0.65, transform: "translateY(16px) scale(0.985)" },
        { opacity: 1, transform: "translateY(0) scale(1)" },
      ],
      [{ opacity: 0.72 }, { opacity: 1 }],
      { duration: 360, easing: SPRING_BOUNCY_EASING },
    );
  }, [transitionKey]);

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
    <div className="mp-shell">
      <div className="mp-wallpaper" aria-hidden="true">
        <img className="mp-wallpaper-img" src={wallpaperSrc} alt="" />
      </div>

      <div className="mp-shell-layout">
        <Sidebar
          brandName={brandName}
          brandLogoSrc={brandLogoSrc}
          navAriaLabel={navAriaLabel}
          items={navItems}
        />

        <div className="mp-main-col">
          <Toolbar
            ariaLabel={toolbarAriaLabel}
            leading={toolbarLeading}
            trailing={toolbarTrailing}
          />

          <div className="mp-scroll-wrap">
            <div
              className={`mp-scroll-edge${scrolled ? " mp-scroll-edge--visible" : ""}`}
              data-testid="scroll-edge"
              aria-hidden="true"
            />
            <div
              ref={scrollRef}
              className="mp-content-scroll"
              data-testid="content-scroll"
              onScroll={handleScroll}
            >
              <main ref={slotRef} className="mp-page-slot">
                {children}
              </main>
            </div>
          </div>
        </div>
      </div>
    </div>
  );
}
