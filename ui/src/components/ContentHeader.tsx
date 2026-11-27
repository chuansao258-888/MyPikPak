import { useEffect, useId, useLayoutEffect, useRef, useState, type KeyboardEvent, type PointerEvent, type ReactNode } from "react";
import { Icon } from "./Icon";
import { PageHeader } from "./PageHeader";

export interface BreadcrumbItem {
  id: string | null;
  name: string;
}

export type CollectionViewMode = "grid" | "list";

export interface ContentHeaderLabels {
  title: string;
  breadcrumbNavLabel: string;
  collapsedAncestorsLabel: string;
  collapsedMenuLabel: string;
  gridViewLabel: string;
  listViewLabel: string;
  selectionCountText: (count: number) => string;
  toggleAllSelectionLabel: (allSelected: boolean) => string;
}

export function SelectionCount({ count, text }: { count: number; text: string }) {
  const digits = String(count);
  const start = text.indexOf(digits);
  if (start < 0) return <span>{text}</span>;
  return (
    <span className="mp-selection-caption" aria-label={text}>
      {text.slice(0, start)}
      <span key={count} className="mp-selection-count">{digits}</span>
      {text.slice(start + digits.length)}
    </span>
  );
}

export interface ContentHeaderProps {
  breadcrumbs: readonly BreadcrumbItem[];
  rootSummary?: string;
  meta?: ReactNode;
  titleLeading?: ReactNode;
  sortControl?: ReactNode;
  viewMode: CollectionViewMode;
  viewGlobalToggle?: { checked: boolean; onToggle: () => void };
  selectedCount: number;
  allSelected: boolean;
  totalLoadedCount: number;
  compactBreadcrumbs?: boolean;
  labels: ContentHeaderLabels;
  onNavigateCrumb: (segment: BreadcrumbItem) => void;
  onChangeViewMode: (mode: CollectionViewMode) => void;
  onToggleSelectAll: () => void;
}

export function ContentHeader({
  breadcrumbs,
  rootSummary,
  meta,
  titleLeading,
  sortControl,
  viewMode,
  viewGlobalToggle,
  selectedCount,
  allSelected,
  totalLoadedCount,
  compactBreadcrumbs = false,
  labels,
  onNavigateCrumb,
  onChangeViewMode,
  onToggleSelectAll,
}: ContentHeaderProps) {
  const [menuOpen, setMenuOpen] = useState(false);
  const [breadcrumbOverflow, setBreadcrumbOverflow] = useState(false);
  const menuId = useId();
  const breadcrumbRef = useRef<HTMLElement>(null);
  const measureRef = useRef<HTMLOListElement>(null);
  const overflowWrapRef = useRef<HTMLDivElement>(null);
  const triggerRef = useRef<HTMLButtonElement>(null);
  const menuItemsRef = useRef<Array<HTMLButtonElement | null>>([]);
  const wasOpenRef = useRef(false);

  const shouldCollapse = rootSummary === undefined && breadcrumbs.length > 2
    && (compactBreadcrumbs || breadcrumbOverflow);
  const hiddenAncestors = shouldCollapse
    ? breadcrumbs.slice(0, compactBreadcrumbs ? -1 : -2)
    : [];
  const visibleSegments = shouldCollapse
    ? breadcrumbs.slice(compactBreadcrumbs ? -1 : -2)
    : breadcrumbs;

  useEffect(() => {
    setMenuOpen(false);
  }, [breadcrumbs]);

  useLayoutEffect(() => {
    const nav = breadcrumbRef.current;
    const measure = measureRef.current;
    if (!nav || !measure || rootSummary !== undefined) return;
    const update = () => setBreadcrumbOverflow(measure.scrollWidth > nav.clientWidth + 1);
    update();
    const observer = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(update);
    observer?.observe(nav);
    return () => observer?.disconnect();
  }, [breadcrumbs, rootSummary]);

  useEffect(() => {
    if (menuOpen) {
      wasOpenRef.current = true;
      const firstItem = menuItemsRef.current[0];
      firstItem?.focus();
    } else if (wasOpenRef.current) {
      wasOpenRef.current = false;
      triggerRef.current?.focus();
    }
  }, [menuOpen]);

  useEffect(() => {
    if (!menuOpen) {
      return;
    }

    const handlePointerDown = (event: globalThis.PointerEvent) => {
      if (
        overflowWrapRef.current &&
        event.target instanceof Node &&
        !overflowWrapRef.current.contains(event.target)
      ) {
        setMenuOpen(false);
      }
    };

    const handleKeyDown = (event: globalThis.KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        setMenuOpen(false);
      }
    };

    document.addEventListener("pointerdown", handlePointerDown);
    document.addEventListener("keydown", handleKeyDown);
    return () => {
      document.removeEventListener("pointerdown", handlePointerDown);
      document.removeEventListener("keydown", handleKeyDown);
    };
  }, [menuOpen]);

  const handleViewSwitchPointerMove = (event: PointerEvent<HTMLDivElement>) => {
    const rect = event.currentTarget.getBoundingClientRect();
    event.currentTarget.style.setProperty("--mx", `${event.clientX - rect.left}px`);
    event.currentTarget.style.setProperty("--my", `${event.clientY - rect.top}px`);
  };

  const handleMenuKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    const items = menuItemsRef.current.filter((item): item is HTMLButtonElement => item !== null);
    if (items.length === 0) {
      return;
    }

    const currentIndex = items.findIndex((item) => item === document.activeElement);
    if (event.key === "ArrowDown") {
      event.preventDefault();
      const next = items[(currentIndex + 1) % items.length];
      next?.focus();
    } else if (event.key === "ArrowUp") {
      event.preventDefault();
      const prev = items[(currentIndex - 1 + items.length) % items.length];
      prev?.focus();
    } else if (event.key === "Home") {
      event.preventDefault();
      items[0]?.focus();
    } else if (event.key === "End") {
      event.preventDefault();
      items[items.length - 1]?.focus();
    } else if (event.key === "Tab") {
      setMenuOpen(false);
    }
  };

  return (
    <PageHeader
      title={labels.title}
      leading={titleLeading}
      meta={meta}
      controls={<>
          {sortControl}
          <div
            className="mp-view-toggle mp-lit"
            role="group"
            aria-label={`${labels.gridViewLabel} / ${labels.listViewLabel}`}
            onPointerMove={handleViewSwitchPointerMove}
          >
            <button
              type="button"
              className="mp-view-toggle-btn"
              aria-label={labels.gridViewLabel}
              aria-pressed={viewMode === "grid"}
              onClick={() => onChangeViewMode("grid")}
            >
              <Icon name="grid" size={20} />
            </button>
            <button
              type="button"
              className="mp-view-toggle-btn"
              aria-label={labels.listViewLabel}
              aria-pressed={viewMode === "list"}
              onClick={() => onChangeViewMode("list")}
            >
              <Icon name="list" size={20} />
            </button>
          </div>
          {viewGlobalToggle ? (
            <button
              type="button"
              className="mp-view-global-btn mp-press"
              role="switch"
              aria-checked={viewGlobalToggle.checked}
              aria-label="应用到所有文件夹"
              title="应用到所有文件夹"
              onClick={viewGlobalToggle.onToggle}
            >
              <span>应用到所有文件夹</span>
              <span className="mp-toggle" aria-hidden="true" />
            </button>
          ) : null}
      </>}
      rightSlot={selectedCount > 0 && totalLoadedCount > 0 ? (
          <div className="mp-selection-header">
            <SelectionCount count={selectedCount} text={labels.selectionCountText(selectedCount)} />
            <button
              type="button"
              className="mp-selection-toggle mp-press"
              aria-label={labels.toggleAllSelectionLabel(allSelected)}
              title={labels.toggleAllSelectionLabel(allSelected)}
              onClick={onToggleSelectAll}
            >
              <Icon name="minus-circle" size={20} />
            </button>
          </div>
        ) : undefined}
    >

      {meta ? null : rootSummary !== undefined ? (
        <div className="mp-breadcrumb-row">{rootSummary}</div>
      ) : (
        <>
          <ol ref={measureRef} className="mp-crumb-list mp-crumb-measure" aria-hidden="true">
            {breadcrumbs.map((segment, index) => (
              <li key={`${segment.id ?? "__root__"}-measure`} className="mp-crumb-item">
                {index > 0 ? <span>/</span> : null}<span className="mp-crumb-current">{segment.name}</span>
              </li>
            ))}
          </ol>
          <nav ref={breadcrumbRef} className="mp-breadcrumb-row" aria-label={labels.breadcrumbNavLabel}>
          {hiddenAncestors.length > 0 ? (
            <div className="mp-crumb-overflow-wrap" ref={overflowWrapRef}>
              <button
                ref={triggerRef}
                type="button"
                className="mp-crumb-btn"
                aria-label={labels.collapsedAncestorsLabel}
                aria-haspopup="menu"
                aria-expanded={menuOpen}
                aria-controls={menuOpen ? menuId : undefined}
                onClick={() => setMenuOpen((prev) => !prev)}
              >
                <Icon name="ellipsis" size={16} />
              </button>
              <span aria-hidden="true">/</span>
              {menuOpen ? (
                <div
                  id={menuId}
                  role="menu"
                  aria-label={labels.collapsedMenuLabel}
                  className="mp-crumb-popover mp-glass mp-glass-menu"
                  onKeyDown={handleMenuKeyDown}
                >
                  {hiddenAncestors.map((ancestor, idx) => (
                    <button
                      key={ancestor.id ?? "__root__"}
                      ref={(el) => {
                        menuItemsRef.current[idx] = el;
                      }}
                      type="button"
                      role="menuitem"
                      className="mp-crumb-menu-item"
                      onClick={() => {
                        setMenuOpen(false);
                        onNavigateCrumb(ancestor);
                      }}
                    >
                      <Icon name="folder" size={16} />
                      <span title={ancestor.name}>{ancestor.name}</span>
                    </button>
                  ))}
                </div>
              ) : null}
            </div>
          ) : null}

          <ol className="mp-crumb-list">
            {visibleSegments.map((segment, index) => {
              const isCurrent = index === visibleSegments.length - 1;
              return (
                <li key={segment.id ?? "__root__"} className="mp-crumb-item">
                  {index > 0 ? <span aria-hidden="true">/</span> : null}
                  {isCurrent ? (
                    <span className="mp-crumb-current" aria-current="location" title={segment.name}>
                      {segment.name}
                    </span>
                  ) : (
                    <button
                      type="button"
                      className="mp-crumb-btn"
                      title={segment.name}
                      onClick={() => onNavigateCrumb(segment)}
                    >
                      {segment.name}
                    </button>
                  )}
                </li>
              );
            })}
          </ol>

        </nav>
        </>
      )}
    </PageHeader>
  );
}
