/**
 * Client-side name validation mirroring the Rust entry validation (core write.rs)
 * so the primary button can be disabled before any provider call. The Rust layer
 * re-validates authoritatively.
 */
export function validateEntryName(name: string): string | null {
  if (name.trim().length === 0) {
    return "名称不能为空。";
  }
  if (name === "." || name === "..") {
    return "不能使用 . 或 .. 作为名称。";
  }
  if (name.split("").some((char) => {
    const code = char.charCodeAt(0);
    return code < 0x20 || code === 0x7f || char === "/" || char === "\\";
  })) {
    return "名称不能包含控制字符、/ 或 \\ 字符。";
  }
  return null;
}
