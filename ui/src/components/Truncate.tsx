import { createContext, isValidElement, useContext, type ElementType, type ReactNode } from "react";
import "./works/truncate.css";

export type TruncateLines = 1 | 2;

interface TruncateContextValue {
  lines: TruncateLines;
  title: string;
}

const TruncateContext = createContext<TruncateContextValue>({ lines: 1, title: "" });

function plainText(node: ReactNode): string {
  if (typeof node === "string" || typeof node === "number") return String(node);
  if (Array.isArray(node)) return node.map(plainText).join("");
  if (isValidElement<{ children?: ReactNode }>(node)) return plainText(node.props.children);
  return "";
}

function truncateClass(lines: TruncateLines): string {
  return lines === 2 ? "mp-text-clamp-2" : "mp-text-truncate";
}

function joinClassNames(truncate: string, className?: string): string {
  return className ? `${truncate} ${className}` : truncate;
}

export interface TruncateProps {
  text?: string;
  children?: ReactNode;
  lines?: TruncateLines;
  as?: ElementType;
  className?: string;
  title?: string;
}

function TruncateRoot({ text, children, lines = 1, as, className, title }: TruncateProps) {
  const Tag = (as ?? "span") as ElementType;
  const content = children ?? text;
  const resolvedTitle = title ?? text ?? plainText(content);
  return (
    <TruncateContext.Provider value={{ lines, title: resolvedTitle }}>
      <Tag className={joinClassNames(truncateClass(lines), className)} title={resolvedTitle}>
        {content}
      </Tag>
    </TruncateContext.Provider>
  );
}

export interface TruncatePartProps {
  text?: string;
  children?: ReactNode;
  lines?: TruncateLines;
  as?: ElementType;
  className?: string;
  title?: string;
}

function TruncatePart({ text, children, lines, as, className, title }: TruncatePartProps) {
  const context = useContext(TruncateContext);
  const Tag = (as ?? "span") as ElementType;
  const content = children ?? text;
  const effectiveLines = lines ?? context.lines;
  const resolvedTitle = title ?? text ?? (plainText(content) || context.title);
  return (
    <Tag className={joinClassNames(truncateClass(effectiveLines), className)} title={resolvedTitle}>
      {content}
    </Tag>
  );
}

export const Truncate = Object.assign(TruncateRoot, { Part: TruncatePart });
