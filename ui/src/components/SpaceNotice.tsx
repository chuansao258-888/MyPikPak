import { createContext, useContext, useEffect, type ReactNode } from "react";
import { Button } from "./Button";
import { InlineNotice } from "./InlineNotice";
import { formatByteSize } from "../domain/format";

/** Copy arrives from `locales/zh-CN/driveSpace`; components carry none. */
export interface SpaceNoticeLabels<C extends string = string> {
  message: (code: C, undone?: string) => string;
  viewSpace: string;
}

export interface SpaceShortfallLabels {
  shortfall: (free: string) => string;
}

export type DriveSpaceLabels<C extends string = string> = SpaceNoticeLabels<C> & SpaceShortfallLabels;

/**
 * SPC-B04/B05/B06: the app-level entry every 「查看空间」 goes through, the one
 * ACC-Q01 re-read after a refusal, and the one pure shortfall lookup the hint
 * reads. Mounted once by the workspace shell.
 */
export interface SpaceNoticeContextValue {
  openQuota: (origin: HTMLElement | null) => void;
  refreshSpace: () => void;
  shortfall: (needBytes: number | null | undefined) => { freeBytes: number; shortfallBytes: number } | null;
}

export const SpaceNoticeContext = createContext<SpaceNoticeContextValue | null>(null);

/** SPC-B05: the shortfall result for one known total, from the app context. */
export function useSpaceShortfall(needBytes: number | null | undefined) {
  const space = useContext(SpaceNoticeContext);
  return space?.shortfall(needBytes) ?? null;
}

export interface SpaceNoticeProps<C extends string = string> {
  code: C;
  labels: SpaceNoticeLabels<C>;
  /** SPC-B04: what was not done, already worded by the caller's locale. */
  undone?: string;
  size?: "md" | "sm";
  fullWidth?: boolean;
  className?: string;
  onDismiss?: () => void;
  dismissLabel?: string;
  /** SPC-B06: passive rows of old failures never trigger the space re-read. */
  refreshOnMount?: boolean;
  /** UI-79: a card of its own lays the sentence and 「查看空间」 out itself; no notice is drawn in it. */
  children?: (message: string, viewSpace: ReactNode) => ReactNode;
}

/** SPC-B04: one sentence, one action, in every place a quota refusal appears. */
// reuse-ignore: SPC-B04 entry point; InlineNotice stays as its rendering primitive
export function SpaceNotice<C extends string>({
  code,
  labels,
  undone,
  size = "md",
  fullWidth = false,
  className,
  onDismiss,
  dismissLabel,
  refreshOnMount = true,
  children,
}: SpaceNoticeProps<C>) {
  const space = useContext(SpaceNoticeContext);
  const refreshSpace = space?.refreshSpace;
  useEffect(() => {
    if (refreshOnMount) refreshSpace?.();
  }, [refreshSpace, code, refreshOnMount]);
  const message = labels.message(code, undone);
  const viewSpace = space ? (
    <Button variant="secondary" size="sm" data-space-quota-trigger onClick={(event) => space.openQuota(event.currentTarget)}>
      {labels.viewSpace}
    </Button>
  ) : undefined;
  if (children) return children(message, viewSpace);
  return (
    <InlineNotice
      tone="error"
      size={size}
      fullWidth={fullWidth}
      className={className}
      message={message}
      onDismiss={onDismiss}
      dismissLabel={dismissLabel}
      action={viewSpace}
    />
  );
}

export interface SpaceShortfallHintProps {
  /** SPC-B05: null while any chosen size is unknown — then there is no line. */
  needBytes: number | null;
  labels: SpaceShortfallLabels;
  className?: string;
}

/** SPC-B05: the one pre-start line; it informs and never blocks. */
// reuse-ignore: SPC-B05 render-only wrapper around the pure domain shortfall helper
export function SpaceShortfallHint({ needBytes, labels, className }: SpaceShortfallHintProps) {
  const shortfall = useSpaceShortfall(needBytes);
  if (!shortfall) return null;
  return (
    <InlineNotice
      tone="info"
      size="sm"
      className={className}
      message={labels.shortfall(formatByteSize(shortfall.freeBytes, "file", "", { compact: true }))}
    />
  );
}
