export interface DirLabelParts {
  head: string;
  tail: string;
}

export function splitDirLabel(label: string): DirLabelParts {
  const withoutTrailing = label.replace(/[\\/]+$/, "");
  const separator = Math.max(withoutTrailing.lastIndexOf("\\"), withoutTrailing.lastIndexOf("/"));
  if (separator <= 0) {
    return { head: "", tail: label };
  }
  // The separator belongs to the tail; trailing separators stay with it too.
  return { head: label.slice(0, separator), tail: label.slice(separator) };
}