import { useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { Button, Icon, useDismissOnOutsideClick } from "../../../components";
import { useFloatingPlacement } from "../../../components/floating";
import { zhCN } from "../../../locales/zh-CN";
import type { UploadMode } from "../state/types";

const labels = zhCN.uploads;

export function UploadMenu({ disabled, title, onPick }: {
  disabled?: boolean;
  title?: string;
  onPick: (mode: UploadMode) => void;
}) {
  const [anchor, setAnchor] = useState<HTMLButtonElement | null>(null);
  const menu = useRef<HTMLDivElement>(null);
  const floating = useFloatingPlacement({
    anchor,
    floatingRef: menu,
    placement: "bottom-end",
    offset: 7,
    margin: 8,
    open: Boolean(anchor),
  });
  useEffect(() => {
    if (!anchor) return;
    menu.current?.querySelector("button")?.focus();
    const dismiss = () => setAnchor(null);
    window.addEventListener("resize", dismiss);
    return () => {
      window.removeEventListener("resize", dismiss);
    };
  }, [anchor]);

  useDismissOnOutsideClick({
    open: Boolean(anchor),
    refs: [menu, { current: anchor }],
    onDismiss: () => setAnchor(null),
    closeOnEscape: false,
  });
  const close = () => { anchor?.focus({ preventScroll: true }); setAnchor(null); };
  return <>
    <Button variant="primary" className="mp-toolbar-action mp-upload-trigger"
      disabled={disabled} title={title} aria-haspopup="menu" aria-expanded={Boolean(anchor)}
      onClick={(event) => anchor ? close() : setAnchor(event.currentTarget)}>
      <Icon name="plus" size={16} /><span>{labels.toolbar}</span>
    </Button>
    {anchor ? createPortal(
      <>
      <div ref={menu} className="mp-drive-menu mp-glass mp-glass-menu mp-upload-menu"
        role="menu" aria-label={labels.title} style={floating.style}
        onKeyDown={(event) => {
          if (event.key === "Escape" || event.key === "Tab") {
            if (event.key === "Escape") event.preventDefault();
            close();
          } else if (["ArrowUp", "ArrowDown", "Home", "End"].includes(event.key)) {
            event.preventDefault();
            const items = Array.from(event.currentTarget.querySelectorAll("button"));
            const current = items.findIndex((item) => item === document.activeElement);
            const next = event.key === "Home" ? 0 : event.key === "End" ? items.length - 1
              : (current + (event.key === "ArrowUp" ? -1 : 1) + items.length) % items.length;
            items[next]?.focus();
          }
        }}>
        <div className="mp-sort-heading mp-upload-menu-heading">{labels.title}</div>
        {(["files", "folder"] as const).map((mode) => (
          <button type="button" role="menuitem" key={mode}
            aria-describedby={`upload-hint-${mode}`} onClick={() => { close(); onPick(mode); }}>
            <Icon name={mode === "files" ? "doc" : "folder"} size={16} />
            <span>{labels.pick[mode]}</span>
          </button>
        ))}
        {(["files", "folder"] as const).map((mode) => (
          <span key={mode} id={`upload-hint-${mode}`} className="mp-sr-only">{labels.pickHint[mode]}</span>
        ))}
      </div>
      </>, document.body,
    ) : null}
  </>;
}
