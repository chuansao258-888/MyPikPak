import { describe, expect, it } from "vitest";
import {
  formatByteSize,
  formatCount,
  formatDetailTime,
  formatListTime,
  formatMediaDuration,
} from "../../src/domain/format";

describe("uif_r26_format", () => {
  it("format_count_and_duration_cover_audit_cases", () => {
    expect(formatCount(0)).toBe("0");
    expect(formatCount(999)).toBe("999");
    expect(formatCount(1_000)).toBe("1,000");
    expect(formatCount(1_234_567)).toBe("1,234,567");
    expect(formatCount(Number.NaN)).toBe("—");

    expect(formatMediaDuration(0)).toBe("0:00");
    expect(formatMediaDuration(5_000)).toBe("0:05");
    expect(formatMediaDuration(65_000)).toBe("1:05");
    expect(formatMediaDuration(3_600_000)).toBe("1:00:00");
    expect(formatMediaDuration(3_723_000)).toBe("1:02:03");
    expect(formatMediaDuration(3_600_000, { hours: false })).toBe("60:00");
    expect(formatMediaDuration(65_000, { hours: true })).toBe("0:01:05");
    expect(formatMediaDuration(Number.NaN)).toBe("0:00");
  });

  it("format_byte_size_and_times_cover_audit_cases", () => {
    expect(formatByteSize(0, "file", "—")).toBe("0 B");
    expect(formatByteSize(1023, "file", "—")).toBe("1023 B");
    expect(formatByteSize(1024, "file", "—")).toBe("1.0 KB");
    expect(formatByteSize(1.5 * 1024 ** 2, "file", "—")).toBe("1.5 MB");
    expect(formatByteSize(1.8 * 1024 ** 3, "file", "—")).toBe("1.80 GB");
    expect(formatByteSize(null, "file", "未知")).toBe("未知");
    expect(formatByteSize(10, "folder", "—")).toBe("—");
    expect(formatByteSize(2 * 1024 ** 3, "file", "", { unit: "MB", fractionDigits: 1 })).toBe(
      "2048.0 MB",
    );
    expect(formatByteSize(0, "file", "", { unit: "MB", fractionDigits: 1 })).toBe("0.0 MB");

    const now = new Date(2026, 10, 22, 14, 20).getTime();
    expect(formatListTime(new Date(2026, 10, 22, 14, 20).getTime(), now)).toBe("今天 14:20");
    expect(formatListTime(new Date(2026, 10, 21, 9, 5).getTime(), now)).toBe("昨天");
    expect(formatListTime(new Date(2026, 10, 18, 10, 0).getTime(), now)).toBe("周三");
    expect(formatListTime(null, now)).toBe("—");

    expect(formatDetailTime(new Date(2026, 10, 20, 16, 0).getTime())).toBe("2026/11/20 16:00");
    expect(formatDetailTime(Date.UTC(2026, 10, 20), { dateOnly: true, utc: true })).toBe(
      "2026/11/20",
    );
    expect(
      formatDetailTime(Date.UTC(2026, 10, 20), { dateOnly: true, utc: true, style: "long" }),
    ).toBe("2026年11月20日");
    expect(formatDetailTime(null)).toBe("—");
  });
});
