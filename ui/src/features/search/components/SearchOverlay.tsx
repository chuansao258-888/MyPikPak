import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { Button, Icon } from "../../../components";
import { zhCN } from "../../../locales/zh-CN";
import type { SearchFilter } from "../state/types";

const CHIP_ORDER: SearchFilter[] = ["starred", "audio", "image", "video", "folder", "shared", "uploaded"];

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
  const [position, setPosition] = useState<{ top: number; left: number } | null>(null);

  useLayoutEffect(() => {
    if (!anchor) return;
    const rect = anchor.getBoundingClientRect();
    setPosition({
      top: (anchor.closest(".mp-toolbar") ?? anchor).getBoundingClientRect().bottom + 8,
      left: Math.min(rect.left, Math.max(16, window.innerWidth - 520 - 16)),
    });
  }, [anchor]);

  useEffect(() => {
    setConfirmClear(false);
  }, [history.length]);

  useEffect(() => {
    const onPointerDown = (event: PointerEvent) => {
      const target = event.target as HTMLElement;
      if (panel.current?.contains(target) || anchor?.contains(target)) return;
      onClose();
    };
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.stopPropagation();
        onClose();
      }
    };
    document.addEventListener("pointerdown", onPointerDown, true);
    document.addEventListener("keydown", onKeyDown, true);
    return () => {
      document.removeEventListener("pointerdown", onPointerDown, true);
      document.removeEventListener("keydown", onKeyDown, true);
    };
  }, [anchor, onClose]);

  if (!anchor || !position) return null;
  const chips = CHIP_ORDER.filter((chip) => supportedFilters.includes(chip));

  return createPortal(
    <div
      ref={panel}
      role="dialog"
      aria-label={zhCN.search.overlayAriaLabel}
      className="mp-search-overlay mp-glass"
      style={{ top: position.top, left: position.left }}
    >
      <div className="mp-search-overlay-body">
        <div className="mp-search-section-header">
          <span className="mp-search-section-title">{zhCN.search.historyTitle}</span>
          {history.length > 0 && !confirmClear ? (
            <button type="button" className="mp-search-link-action" onClick={() => setConfirmClear(true)}>
              {zhCN.search.clearHistory}
            </button>
          ) : null}
          {confirmClear ? (
            <span className="mp-search-clear-confirm">
              <span>{zhCN.search.clearHistoryConfirm}</span>
              <Button variant="secondary" size="sm" onClick={() => setConfirmClear(false)}>
                {zhCN.search.cancel}
              </Button>
              <Button variant="primary" size="sm" className="mp-btn-danger-solid" onClick={() => { onClearHistory(); setConfirmClear(false); }}>
                {zhCN.search.clearHistory}
              </Button>
            </span>
          ) : null}
        </div>
        {history.length > 0 ? (
          <div className="mp-search-history-rows">
            {history.map((keyword) => (
              <div key={keyword} className="mp-search-history-row">
                <button type="button" className="mp-search-history-keyword" onClick={() => onSubmit(keyword)}>
                  <Icon name="clock" size={16} />
                  <span>{keyword}</span>
                </button>
                <button
                  type="button"
                  className="mp-search-history-remove"
                  aria-label={`${zhCN.search.removeHistory} ${keyword}`}
                  title={zhCN.search.removeHistory}
                  onClick={() => onRemoveHistory(keyword)}
                >
                  <Icon name="x" size={14} />
                </button>
              </div>
            ))}
          </div>
        ) : (
          <p className="mp-search-history-empty">{zhCN.search.historyEmpty}</p>
        )}
        <hr className="mp-search-divider" />
        <p className="mp-search-section-title">{zhCN.search.filterTitle}</p>
        <div className="mp-search-chips" role="group" aria-label={zhCN.search.filterAriaLabel}>
          {chips.map((chip) => (
            <button
              type="button"
              key={chip}
              className="mp-filter-chip mp-press"
              aria-pressed={activeFilter === chip}
              onClick={() => onFilterChange(activeFilter === chip ? null : chip)}
            >
              {zhCN.search.filters[chip]}
            </button>
          ))}
        </div>
        {onOpenShareCode ? (
          <>
            <hr className="mp-search-divider" />
            <button type="button" className="mp-search-share-footer" onClick={(event) => { onOpenShareCode(event.currentTarget); }}>
              <Icon name="link" size={20} />
              <span className="mp-search-share-text">
                <span className="mp-search-share-title">{zhCN.search.shareCodeTitle}</span>
                <span className="mp-search-share-subtitle">{zhCN.search.shareCodeSubtitle}</span>
              </span>
              <Icon name="chevron-right" size={20} />
            </button>
          </>
        ) : null}
      </div>
    </div>,
    document.body,
  );
}
