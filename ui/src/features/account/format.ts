import { formatByteSize } from "../../domain/format";

export function formatBytesCompact(bytes: number): string {
  return formatByteSize(bytes, "file", "", { compact: true });
}

export function quotaFraction(usedBytes: number, totalBytes: number): number {
  if (totalBytes <= 0) return 0;
  return Math.min(1, Math.max(0, usedBytes / totalBytes));
}
