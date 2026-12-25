import { useEffect, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { ActionButton, EmptyState, FilterChip, FilterChips, Icon, IconButton, useDismissOnOutsideClick } from "../../../components";
import { ConfirmDialog } from "../../../components/ConfirmDialog";
import { spanAnchor, useFloatingPlacement } from "../../../components/floating";
import { Truncate } from "../../../components/Truncate";
import { zhCN } from "../../../locales/zh-CN";
import type { SearchFilter } from "../state/types";

const CHIP_ORDER: SearchFilter[] = ["starred", "audio", "image", "video", "folder", "shared", "uploaded"];

export const SEARCH_OVERLAY_ID = "mp-search-overlay";

export interface SearchOverlayProps {
  anchor: HTMLElement | null;
  history: string[];
  supportedFilters: SearchFilter[];
  activeFilter: SearchFilter | null;
  /** Chip toggling is exclusive; clearing the filter resets query/selection/cursor (M7-D03). */
  onFilterChange(filter: SearchFilter | null): void;
  onSubmit(keyword: string): void;
  onRemoveHistory(keyword: string): void;
  onClearHistory(): void;
  /** Hidden entirely when the share entry is not available (DESIGN-PREF-27). */
  onOpenShareCode?: (origin: HTMLElement) => void;
  onClose(): void;
}

/** 246 · 原位搜索浮层: 520 px wide, uniform across window sizes (DESIGN-PREF-42). */
export function SearchOverlay({
  anchor,
  history,
  supportedFilters,
  activeFilter,
  onFilterChange,
  onSubmit,
  onRemoveHistory,
  onClearHistory,
  onOpenShareCode,
  onClose,
}: SearchOverlayProps) {
  const panel = useRef<HTMLDivElement>(null);
  const [confirmClear, setConfirmClear] = useState(false);

  const floatingAnchor = useMemo(() => anchor
    ? spanAnchor(
        () => anchor,
        () => anchor.closest<HTMLElement>(".mp-toolbar") ?? anchor,
      )
    : null, [anchor]);

  const floating = useFloatingPlacement({
    anchor: floatingAnchor,
    floatingRef: panel,
    placement: "bottom-start",
    offset: 8,
    margin: 16,
    open: Boolean(anchor),
  });

  useEffect(() => {
    setConfirmClear(false);
  }, [history.length]);

  useDismissOnOutsideClick({
    open: !confirmClear,
    refs: [panel, { current: anchor }],
    onDismiss: onClose,
    capture: true,
    onEscape: (event) => {
      event.stopPropagation();
      onClose();
    },
  });

  // UI-36(a): the overlay closes when focus moves to a node outside the field and the panel. Without a
  // target the focus was lost, not moved: its row was removed or the window went to the background.
  // From there it can arrive outside without another focusout, so the arrival counts as well.
  useEffect(() => {
    if (confirmClear) return undefined;
    const closeFor = (next: EventTarget | null) => {
      if (!(next instanceof Node) || panel.current?.contains(next) || anchor?.contains(next)) return;
      onClose();
    };
    const onFocusOut = (event: FocusEvent) => closeFor(event.relatedTarget);
    const onFocusIn = (event: FocusEvent) => closeFor(event.target);
    document.addEventListener("focusout", onFocusOut);
    document.addEventListener("focusin", onFocusIn);
    return () => {
      document.removeEventListener("focusout", onFocusOut);
      document.removeEventListener("focusin", onFocusIn);
    };
  }, [anchor, confirmClear, onClose]);

  if (!anchor) return null;
  const chips = CHIP_ORDER.filter((chip) => supportedFilters.includes(chip));

  return (
    <>
      {createPortal(
        <div
          ref={panel}
          id={SEARCH_OVERLAY_ID}
          role="dialog"
          aria-label={zhCN.search.overlayAriaLabel}
          className="mp-search-overlay mp-glass"
          tabIndex={-1}
          style={floating.style}
          onKeyDown={(event) => {
            if (event.key !== "ArrowUp") return;
            const row = event.target instanceof Element ? event.target.closest(".mp-search-history-row") : null;
            if (!row || row !== panel.current?.querySelector(".mp-search-history-row")) return;
            event.preventDefault();
            anchor.querySelector<HTMLInputElement>("input")?.focus();
          }}
        >
          <div className="mp-search-overlay-body">
            <div className="mp-search-section-header">
              <span className="mp-search-section-title">{zhCN.search.historyTitle}</span>
              {history.length > 0 && !confirmClear ? (
                <ActionButton intent="link" className="mp-search-link-action" onClick={() => setConfirmClear(true)}>
                  {zhCN.search.clearHistory}
                </ActionButton>
              ) : null}
            </div>
            {history.length > 0 ? (
              <div className="mp-search-history-rows">
                {history.map((keyword) => (
                  <div key={keyword} className="mp-search-history-row">
                    <ActionButton intent="row" className="mp-search-history-keyword" onClick={() => onSubmit(keyword)}>
                      <Icon name="clock" size={16} />
                      <Truncate text={keyword} />
                    </ActionButton>
                    <IconButton size="sm" label={`${zhCN.search.removeHistory} ${keyword}`}
                      type="button"
                      className="mp-search-history-remove"
                      onClick={() => onRemoveHistory(keyword)}
                    >
                      <Icon name="x" size={14} />
                    </IconButton>
                  </div>
                ))}
              </div>
            ) : (
              <EmptyState icon="clock" title={zhCN.search.historyEmpty} description="" />
            )}
            <hr className="mp-search-divider" />
            <p className="mp-search-section-title">{zhCN.search.filterTitle}</p>
            <FilterChips ariaLabel={zhCN.search.filterAriaLabel} className="mp-search-chips">
              {chips.map((chip) => (
                <FilterChip
                  key={chip}
                  selected={activeFilter === chip}
                  className="mp-press"
                  onClick={() => onFilterChange(activeFilter === chip ? null : chip)}
                >
                  {zhCN.search.filters[chip]}
                </FilterChip>
              ))}
            </FilterChips>
            {onOpenShareCode ? (
              <>
                <hr className="mp-search-divider" />
                <ActionButton intent="row" className="mp-search-share-footer" onClick={(event) => { onOpenShareCode(event.currentTarget); }}>
                  <Icon name="link" size={20} />
                  <span className="mp-search-share-text">
                    <span className="mp-search-share-title">{zhCN.search.shareCodeTitle}</span>
                    <span className="mp-search-share-subtitle">{zhCN.search.shareCodeSubtitle}</span>
                  </span>
                  <Icon name="chevron-right" size={20} />
                </ActionButton>
              </>
            ) : null}
          </div>
        </div>,
        document.body,
      )}
      <ConfirmDialog
        open={confirmClear}
        tier="destructive"
        title={zhCN.search.clearHistoryConfirm}
        confirmLabel={zhCN.search.clearHistory}
        cancelLabel={zhCN.search.cancel}
        onConfirm={() => { onClearHistory(); setConfirmClear(false); }}
        onClose={() => setConfirmClear(false)}
      />
    </>
  );
}
