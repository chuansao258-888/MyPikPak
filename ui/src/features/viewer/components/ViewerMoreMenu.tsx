import { useEffect, useRef, type RefObject } from "react";
import { Icon, type IconName } from "../../../components";
import { zhCN } from "../../../locales/zh-CN";
import type { ViewerHostAction } from "../state/types";

interface MenuItemSpec {
  action: ViewerHostAction;
  label: string;
  icon: IconName;
  danger?: boolean;
}

export interface ViewerMoreMenuProps {
  open: boolean;
  starred?: boolean;
  keepLongEdge?: boolean;
  capabilities?: Partial<Record<ViewerHostAction, boolean>>;
  triggerRef: RefObject<HTMLButtonElement | null>;
  onClose: () => void;
  onSelect: (action: ViewerHostAction) => void;
}

export function ViewerMoreMenu({
  open,
  starred = false,
  keepLongEdge = false,
  capabilities,
  triggerRef,
  onClose,
  onSelect,
}: ViewerMoreMenuProps) {
  const menuRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!open) return;
    const firstBtn = menuRef.current?.querySelector<HTMLButtonElement>("button");
    firstBtn?.focus();

    const handlePointerDown = (event: PointerEvent) => {
      const target = event.target as Node | null;
      if (!target) return;
      if (menuRef.current?.contains(target) || triggerRef.current?.contains(target)) {
        return;
      }
      onClose();
    };

    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        event.stopPropagation();
        onClose();
        triggerRef.current?.focus();
      }
    };

    document.addEventListener("pointerdown", handlePointerDown, true);
    document.addEventListener("keydown", handleKeyDown, true);
    return () => {
      document.removeEventListener("pointerdown", handlePointerDown, true);
      document.removeEventListener("keydown", handleKeyDown, true);
    };
  }, [open, onClose, triggerRef]);

  if (!open) return null;

  const isVisible = (action: ViewerHostAction) =>
    capabilities ? capabilities[action] !== false : true;

  const groups: MenuItemSpec[][] = [
    [
      { action: "share", label: zhCN.viewer.menuShare, icon: "share" },
      {
        action: "star",
        label: starred ? zhCN.viewer.menuUnstar : zhCN.viewer.menuStar,
        icon: "star",
      },
      { action: "details", label: zhCN.viewer.menuDetails, icon: "info" },
    ],
    [
      { action: "download", label: zhCN.viewer.menuDownload, icon: "download" },
      { action: "move", label: zhCN.viewer.menuMove, icon: "move" },
      { action: "copy", label: zhCN.viewer.menuCopy, icon: "copy" },
      { action: "rename", label: zhCN.viewer.menuRename, icon: "pencil" },
    ],
    [{ action: "trash", label: zhCN.viewer.menuTrash, icon: "trash", danger: true }],
    [
      {
        action: "keepLongEdge",
        label: zhCN.viewer.menuKeepLongEdge,
        icon: keepLongEdge ? "check" : "maximize",
      },
    ],
  ];

  const visibleGroups = groups
    .map((group) => group.filter((item) => isVisible(item.action)))
    .filter((group) => group.length > 0);

  return (
    <div
      ref={menuRef}
      role="menu"
      aria-label={zhCN.viewer.menuLabel}
      className="mp-viewer-more-menu"
    >
      {visibleGroups.map((group, groupIndex) => (
        <div key={groupIndex} role="group">
          {groupIndex > 0 ? <div className="mp-viewer-more-sep" role="separator" /> : null}
          {group.map((item) => (
            <button
              key={item.action}
              type="button"
              role="menuitem"
              className={`mp-viewer-more-item${item.danger ? " mp-viewer-more-item--danger" : ""}`}
              onClick={() => {
                onSelect(item.action);
                onClose();
              }}
            >
              <Icon name={item.icon} size={16} />
              <span>{item.label}</span>
            </button>
          ))}
        </div>
      ))}
    </div>
  );
}
