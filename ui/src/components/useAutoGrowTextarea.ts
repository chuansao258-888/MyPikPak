import { useLayoutEffect, type RefObject } from "react";

const MAX_LINES = 6;

/** Keeps a textarea between one and six rendered lines without a native resize grip. */
export function useAutoGrowTextarea(
  ref: RefObject<HTMLTextAreaElement | null>,
  value: string,
): void {
  useLayoutEffect(() => {
    const textarea = ref.current;
    if (!textarea) return;

    const style = window.getComputedStyle(textarea);
    const lineHeight = Number.parseFloat(style.lineHeight) || 21;
    const verticalPadding = Number.parseFloat(style.paddingTop) + Number.parseFloat(style.paddingBottom);
    const verticalBorder = Number.parseFloat(style.borderTopWidth) + Number.parseFloat(style.borderBottomWidth);
    const minHeight = lineHeight + verticalPadding + verticalBorder;
    const maxHeight = lineHeight * MAX_LINES + verticalPadding + verticalBorder;

    textarea.style.height = "auto";
    const nextHeight = Math.min(maxHeight, Math.max(minHeight, textarea.scrollHeight + verticalBorder));
    textarea.style.height = `${nextHeight}px`;
    textarea.style.overflowY = textarea.scrollHeight + verticalBorder > maxHeight ? "auto" : "hidden";
  }, [ref, value]);
}
