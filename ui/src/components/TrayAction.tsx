import { useCallback, useEffect, useLayoutEffect, useRef, type RefObject } from "react";
import { flushSync } from "react-dom";
import { IconButton } from "./IconButton";
import type { ActionTrayAction } from "./SelectionActionBar";

interface TrayActionProps {
  action: ActionTrayAction;
  /** Its name stands above the bar now. */
  named: boolean;
  onNamedChange: (named: boolean) => void;
}

/** LC-81: the one button of a bottom tray: an icon, with its name above the bar as soon as the pointer or the
 *  keyboard focus is on it. The span takes the pointer, because a disabled button reports none. */
// reuse-ignore: renders IconButton and adds the name above the bar; it does not replace it
export function TrayAction({ action, named, onNamedChange }: TrayActionProps) {
  // React would render the coming or going of a pointer in a later task, which may miss the frame.
  const nameNow = (next: boolean) => flushSync(() => onNamedChange(next));
  return (
    <span className="mp-tray-action" data-named={named || undefined}
      onPointerEnter={(event) => { if (event.pointerType !== "touch") nameNow(true); }}
      onPointerLeave={() => nameNow(false)}
      onFocus={(event) => { if (event.target.matches(":focus-visible")) onNamedChange(true); }}
      onBlur={() => onNamedChange(false)}
      onClick={() => onNamedChange(false)}>
      <IconButton className={`mp-detail-action${action.tone === "danger" ? " mp-detail-action--danger" : ""}`}
        label={action.label} nativeTitle={false} disabled={action.disabled} pending={action.pending} onClick={action.onSelect}>
        {action.icon}
      </IconButton>
    </span>
  );
}

/** The visible name. It stands beside the bar and not in it, because the bar clips what it holds. */
// reuse-ignore: the label that belongs to one action of the tray; ActionTray is the bar itself
export function TrayCaption({ label, bar }: { label: string; bar: RefObject<HTMLElement | null> }) {
  const caption = useRef<HTMLSpanElement>(null);
  const place = useCallback(() => {
    const button = bar.current?.querySelector("[data-named]")?.getBoundingClientRect();
    if (!button) return;
    caption.current?.style.setProperty("--tray-caption-centre", `${button.left + button.width / 2}px`);
    // The place of the bar without its opening motion; the tray of a task may stand above another bar.
    caption.current?.style.setProperty("--tray-caption-bar-bottom", getComputedStyle(bar.current!).bottom);
  }, [bar]);
  // After every render: other actions may have come or gone, and then the button stands elsewhere.
  useLayoutEffect(place);
  useEffect(() => {
    window.addEventListener("resize", place);
    return () => window.removeEventListener("resize", place);
  }, [place]);
  return <span ref={caption} className="mp-tray-caption" aria-hidden="true">{label}</span>;
}
