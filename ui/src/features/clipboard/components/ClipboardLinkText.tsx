export interface ClipboardLinkTextProps {
  title: string;
  subtitle?: string | null;
  tone?: "default" | "error";
  titleId?: string;
  announce?: boolean;
}

/** LNK-3: the title and subtitle block under the cover, shared by popup and in-page card. */
export function ClipboardLinkText({
  title,
  subtitle,
  tone = "default",
  titleId,
  announce = false,
}: ClipboardLinkTextProps) {
  return (
    <div className="mp-clipboard-link-text">
      <strong id={titleId} className="mp-clipboard-link-title">{title}</strong>
      {subtitle ? (
        <span
          className="mp-clipboard-link-subtitle"
          data-tone={tone}
          role={announce ? "status" : undefined}
        >
          {subtitle}
        </span>
      ) : null}
    </div>
  );
}
