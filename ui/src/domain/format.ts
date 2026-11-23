/** Shared byte-size formatting; unknownLabel avoids coupling domain to locales. */
export function formatByteSize(
  sizeBytes: number | null,
  kind: "folder" | "file",
  unknownLabel: string,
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
