import { render } from "@testing-library/react";
import type { ReactElement } from "react";
import { vi } from "vitest";
import { SpaceNoticeContext, type SpaceNoticeContextValue } from "../../src/components";
import { spaceShortfall, type SpaceQuota } from "../../src/domain/driveSpace";

export const GIB = 1024 ** 3;
/** SPC-B04/B05: 60 GiB free, enough for a rounded hint and larger than small fixtures. */
export const NEAR_FULL: SpaceQuota = { usedBytes: 940 * GIB, totalBytes: 1000 * GIB };

export function spaceContext(overrides: Partial<SpaceNoticeContextValue> = {}) {
  const openQuota = vi.fn();
  const refreshSpace = vi.fn();
  const value: SpaceNoticeContextValue = {
    openQuota,
    refreshSpace,
    shortfall: (needBytes) => spaceShortfall(needBytes, NEAR_FULL),
    ...overrides,
  };
  return { value, openQuota, refreshSpace };
}

export function renderWithSpace(ui: ReactElement, overrides: Partial<SpaceNoticeContextValue> = {}) {
  const context = spaceContext(overrides);
  const view = render(
    <SpaceNoticeContext.Provider value={context.value}>{ui}</SpaceNoticeContext.Provider>,
  );
  return { ...view, ...context };
}
