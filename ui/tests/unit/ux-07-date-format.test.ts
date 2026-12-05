import { describe, expect, it } from "vitest";
import { formatDetailTime, formatListTime, LOADING_COPY } from "../../src/domain/format";

describe("ux_07_date_format_rules", () => {
  const nowDate = new Date(2026, 10, 22, 14, 20);
  const now = nowDate.getTime();
  it.each([
    [new Date(2026, 10, 22, 14, 20).getTime(), "今天 14:20"],
    [new Date(2026, 10, 21, 9, 5).getTime(), "昨天"],
    [new Date(2026, 10, 18, 10, 0).getTime(), "周三"],
    [new Date(2026, 10, 14, 10, 0).getTime(), "2026/11/14"],
    [new Date(2025, 11, 31, 10, 0).getTime(), "2025/12/31"],
    [new Date(2026, 10, 23, 10, 0).getTime(), "2026/11/23"],
    [Number.NaN, "—"],
    [null, "—"],
  ])("formats list timestamp %s as %s", (ms, expected) => expect(formatListTime(ms, now)).toBe(expected));

  it("formats detail time and exposes the shared loading copy", () => {
    expect(formatDetailTime(new Date(2026, 10, 20, 16, 0).getTime())).toBe("2026/11/20 16:00");
    expect(formatDetailTime(null)).toBe("—");
    expect(LOADING_COPY).toBe("正在加载…");
    expect(formatListTime(now, Number.NaN)).toBe("2026/11/22");
  });
});
