/** Shared byte-size formatting; unknownLabel avoids coupling domain to locales. */
export function formatByteSize(
  sizeBytes: number | null,
  kind: "folder" | "file",
  unknownLabel: string,
  options?: { compact?: boolean },
): string {
  if (kind === "folder") {
    return "—";
  }
  if (sizeBytes === null) {
    return unknownLabel;
  }
  if (sizeBytes < 1024) {
    return `${sizeBytes} B`;
  }
  if (options?.compact) {
    const units = ["KB", "MB", "GB", "TB"];
    let value = sizeBytes / 1024;
    let index = 0;
    while (value >= 1024 && index < units.length - 1) {
      value /= 1024;
      index += 1;
    }
    return `${value.toFixed(value >= 100 ? 0 : 1)} ${units[index]}`;
  }
  const kb = sizeBytes / 1024;
  if (kb < 1024) {
    return `${kb.toFixed(1)} KB`;
  }
  const mb = kb / 1024;
  if (mb < 1024) {
    return `${mb.toFixed(1)} MB`;
  }
  const gb = mb / 1024;
  return `${gb.toFixed(2)} GB`;
}
