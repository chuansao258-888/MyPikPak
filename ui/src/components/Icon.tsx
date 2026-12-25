export type IconName =
  | "grid"
  | "list"
  | "folder"
  | "collection"
  | "sidebar"
  | "video"
  | "image"
  | "audio"
  | "doc"
  | "archive"
  | "other"
  | "clock"
  | "history"
  | "bell"
  | "chevron-right"
  | "chevron-down"
  | "chevron-up"
  | "chevron-left"
  | "rotate-cw"
  | "info"
  | "maximize"
  | "ellipsis"
  | "check"
  | "minus-circle"
  | "retry"
  | "alert"
  | "logout"
  | "download"
  | "upload"
  | "pause"
  | "play"
  | "trash"
  | "folder-open"
  | "refresh"
  | "star"
  | "sparkle"
  | "pin"
  | "pencil"
  | "move"
  | "copy"
  | "sort"
  | "filter"
  | "share"
  | "plus"
  | "x"
  | "restore"
  | "search"
  | "link"
  | "unlink"
  | "settings"
  | "user"
  | "lock"
  | "phone"
  | "mail"
  | "globe"
  | "key"
  | "captions"
  | "skip-back"
  | "skip-forward"
  | "external-link"
  | "minimize"
  | "volume-muted"
  | "volume-low"
  | "volume-high"
  | "google"
  | "facebook"
  | "apple"
  | "qr-code"
  | "eye"
  | "eye-off";

export interface IconProps {
  name: IconName;
  size?: number;
  className?: string;
}

export function Icon({ name, size = 20, className }: IconProps) {
  return (
    <svg
      width={size}
      height={size}
      viewBox={name === "minus-circle" || name === "sidebar" ? "0 0 20 20" : "0 0 24 24"}
      fill="none"
      stroke="currentColor"
      strokeWidth={1.8}
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
      data-icon={name}
      className={className}
    >
      {renderIconPaths(name)}
    </svg>
  );
}

function renderIconPaths(name: IconName) {
  switch (name) {
    case "share":
      return <path d="M12 15V3m-4 4 4-4 4 4M6 10H4v11h16V10h-2" />;
    case "grid": // Figma 2:93
      return (
        <>
          <path d="M9.5 4H5.5C4.67157 4 4 4.67157 4 5.5V9.5C4 10.3284 4.67157 11 5.5 11H9.5C10.3284 11 11 10.3284 11 9.5V5.5C11 4.67157 10.3284 4 9.5 4Z" fill="currentColor" stroke="none"/>
          <path d="M18.5 4H14.5C13.6716 4 13 4.67157 13 5.5V9.5C13 10.3284 13.6716 11 14.5 11H18.5C19.3284 11 20 10.3284 20 9.5V5.5C20 4.67157 19.3284 4 18.5 4Z" fill="currentColor" stroke="none"/>
          <path d="M9.5 13H5.5C4.67157 13 4 13.6716 4 14.5V18.5C4 19.3284 4.67157 20 5.5 20H9.5C10.3284 20 11 19.3284 11 18.5V14.5C11 13.6716 10.3284 13 9.5 13Z" fill="currentColor" stroke="none"/>
          <path d="M18.5 13H14.5C13.6716 13 13 13.6716 13 14.5V18.5C13 19.3284 13.6716 20 14.5 20H18.5C19.3284 20 20 19.3284 20 18.5V14.5C20 13.6716 19.3284 13 18.5 13Z" fill="currentColor" stroke="none"/>
        </>
      );
    case "list": // Figma 2:99
      return (
        <>
          <path d="M8 6H20M8 12H20M8 18H20"/>
          <path d="M4.5 7.30001C5.21797 7.30001 5.8 6.71798 5.8 6.00001C5.8 5.28204 5.21797 4.70001 4.5 4.70001C3.78203 4.70001 3.2 5.28204 3.2 6.00001C3.2 6.71798 3.78203 7.30001 4.5 7.30001Z" fill="currentColor" stroke="none"/>
          <path d="M4.5 13.3C5.21797 13.3 5.8 12.718 5.8 12C5.8 11.282 5.21797 10.7 4.5 10.7C3.78203 10.7 3.2 11.282 3.2 12C3.2 12.718 3.78203 13.3 4.5 13.3Z" fill="currentColor" stroke="none"/>
          <path d="M4.5 19.3C5.21797 19.3 5.8 18.718 5.8 18C5.8 17.282 5.21797 16.7 4.5 16.7C3.78203 16.7 3.2 17.282 3.2 18C3.2 18.718 3.78203 19.3 4.5 19.3Z" fill="currentColor" stroke="none"/>
        </>
      );
    case "folder": // Figma 497:22785
      return (
        <path d="M3 7C3 6.46957 3.21071 5.96086 3.58579 5.58579C3.96086 5.21071 4.46957 5 5 5H9L11 7H19C19.5304 7 20.0391 7.21071 20.4142 7.58579C20.7893 7.96086 21 8.46957 21 9V17C21 17.5304 20.7893 18.0391 20.4142 18.4142C20.0391 18.7893 19.5304 19 19 19H5C4.46957 19 3.96086 18.7893 3.58579 18.4142C3.21071 18.0391 3 17.5304 3 17V7Z"/>
      );
    case "collection":
      return <><path d="M7 7V5.5A1.5 1.5 0 0 1 8.5 4h9A1.5 1.5 0 0 1 19 5.5V7" /><path d="M5 10V8.5A1.5 1.5 0 0 1 6.5 7h9A1.5 1.5 0 0 1 17 8.5V10" /><rect x="3" y="10" width="16" height="10" rx="2" /></>;
    case "sidebar":
      return <><rect x="2.5" y="3.5" width="15" height="13" rx="2.5" /><path d="M8 3.8v12.4" /></>;
    case "video": // Figma 497:22781
      return (
        <>
          <path d="M5 6H14C15.1046 6 16 6.89543 16 8V16C16 17.1046 15.1046 18 14 18H5C3.89543 18 3 17.1046 3 16V8C3 6.89543 3.89543 6 5 6Z"/>
          <path d="M16 10L21 7V17L16 14"/>
        </>
      );
    case "image": // Figma 497:22788
      return (
        <>
          <path d="M5 5H19C20.1046 5 21 5.89543 21 7V17C21 18.1046 20.1046 19 19 19H5C3.89543 19 3 18.1046 3 17V7C3 5.89543 3.89543 5 5 5Z"/>
          <path d="M10.6 9.99999C10.6 10.8836 9.88368 11.6 9.00002 11.6C8.11637 11.6 7.40002 10.8836 7.40002 9.99999C7.40002 9.11634 8.11637 8.39999 9.00002 8.39999C9.88368 8.39999 10.6 9.11634 10.6 9.99999Z"/>
          <path d="M5 17L9.5 12.5L12.5 15.5L16 12L19 15"/>
        </>
      );
    case "audio": // Figma 497:22793
      return (
        <>
          <path d="M9 18V6L19 4V16"/>
          <path d="M9.4 18C9.4 19.436 8.23594 20.6 6.8 20.6C5.36406 20.6 4.2 19.436 4.2 18C4.2 16.5641 5.36406 15.4 6.8 15.4C8.23594 15.4 9.4 16.5641 9.4 18Z"/>
          <path d="M19.4 16C19.4 17.436 18.2359 18.6 16.8 18.6C15.3641 18.6 14.2 17.436 14.2 16C14.2 14.5641 15.3641 13.4 16.8 13.4C18.2359 13.4 19.4 14.5641 19.4 16Z"/>
        </>
      );
    case "doc": // Figma 497:22777
      return (
        <>
          <path d="M6 3H14L18 7V21H6V3Z"/>
          <path d="M14 3V7H18"/>
        </>
      );
    case "archive": // Figma 497:22798
      return (
        <>
          <path d="M10.0002 12.0016V11.0016"/>
          <path d="M10.0002 17.9985V15.9984"/>
          <path d="M10.0002 7V6"/>
          <path d="M13.9998 2.00159V6.00158C13.9998 6.53202 14.2105 7.04072 14.5856 7.41579C14.9606 7.79087 15.4693 8.00159 15.9998 8.00159H19.9998"/>
          <path d="M15.5002 22.0015H18.0002C18.5306 22.0015 19.0393 21.7908 19.4144 21.4158C19.7894 21.0407 20.0002 20.532 20.0002 20.0016V7.00159L15.0002 2.00159H6.00019C5.46977 2.00159 4.96105 2.2123 4.58598 2.58737C4.21091 2.96244 4.0002 3.47116 4.0002 4.00159V20.0016C4.00027 20.3566 4.09484 20.7052 4.27419 21.0115"/>
          <path d="M9.99981 22C11.1044 22 11.9998 21.1045 11.9998 20C11.9998 18.8954 11.1044 18 9.99981 18C8.89524 18 7.9998 18.8954 7.9998 20C7.9998 21.1045 8.89524 22 9.99981 22Z"/>
        </>
      );
    case "other":
      return (
        <>
          <path d="M7 3.5h7l4 4v12a1 1 0 0 1-1 1H7a1 1 0 0 1-1-1v-15a1 1 0 0 1 1-1z" />
          <path d="M14 3.5v4h4" />
        </>
      );
    case "clock":
      return (
        <>
          <circle cx="12" cy="12" r="8" />
          <path d="M12 8v4.5l3 1.8" />
        </>
      );
    case "history": // UI-27: clock with a counter-clockwise arrow, same stroke as the other nav icons
      return (
        <>
          <path d="M4 12a8 8 0 1 0 2.4-5.7" />
          <path d="M4 4.5V8h3.5" />
          <path d="M12 8v4.5l3 1.8" />
        </>
      );
    case "bell":
      return (
        <>
          <path d="M6 16v-5a6 6 0 0 1 12 0v5l1.5 2h-15L6 16Z" />
          <path d="M10 20a2 2 0 0 0 4 0" />
        </>
      );
    case "sort":
      return (
        <>
          <path d="M7 6.5h10" />
          <path d="M7 12h7" />
          <path d="M7 17.5h4" />
        </>
      );
    case "filter":
      return <path d="M4 5h16l-6 7.5V19l-4-2v-4.5L4 5Z" />;
    case "chevron-down":
      return <path d="M6.5 9.5 12 15l5.5-5.5" />;
    case "chevron-right":
      return <path d="M9.5 6.5L15 12l-5.5 5.5" />;
    case "ellipsis":
      return (
        <>
          <circle cx="6" cy="12" r="1.3" fill="currentColor" stroke="none" />
          <circle cx="12" cy="12" r="1.3" fill="currentColor" stroke="none" />
          <circle cx="18" cy="12" r="1.3" fill="currentColor" stroke="none" />
        </>
      );
    case "check":
      return <path d="M5 12.5l4.5 4.5L19 7.5" />;
    case "minus-circle": // Figma 644:3630
      return (
        <>
          <rect width="20" height="20" rx="10" fill="var(--color-accent)" stroke="none"/>
          <rect x="5" y="9" width="10" height="2" rx="1" fill="white" stroke="none"/>
        </>
      );
    case "retry":
    case "refresh":
      return <path d="M19 12a7 7 0 1 1-2.05-4.95M19 5v4h-4" />;
    case "alert":
      return (
        <>
          <circle cx="12" cy="12" r="8" />
          <path d="M12 8v5M12 16h.01" />
        </>
      );
    case "download":
      return (
        <>
          <path d="M12 4v10M8 10.5l4 4 4-4" />
          <path d="M5 19h14" />
        </>
      );
    case "upload":
      return (
        <>
          <path d="M12 20V10M8 13.5l4-4 4 4" />
          <path d="M5 5h14" />
        </>
      );
    case "pause":
      return (
        <>
          <rect x="7.5" y="5" width="3" height="14" rx="1" fill="currentColor" stroke="none" />
          <rect x="13.5" y="5" width="3" height="14" rx="1" fill="currentColor" stroke="none" />
        </>
      );
    case "play":
      return <path d="M8 5.5v13l11-6.5z" fill="currentColor" stroke="none" />;
    case "trash":
      return (
        <>
          <path d="M4.5 7h15M9.5 7V5h5v2" />
          <path d="M6.5 7l1 13h9l1-13" />
          <path d="M10 11v5.5M14 11v5.5" />
        </>
      );
    case "folder-open":
      return (
        <>
          <path d="M3 8V6a1 1 0 0 1 1-1h5l2 2h8a1 1 0 0 1 1 1v2" />
          <path d="M3 8h18l-2.1 9.4a1 1 0 0 1-1 .6H6.1a1 1 0 0 1-1-.6L3 8z" />
        </>
      );
    case "logout":
      return (
        <>
          <path d="M10 5.5H6.5A1.5 1.5 0 0 0 5 7v10a1.5 1.5 0 0 0 1.5 1.5H10" />
          <path d="M14 8l4 4-4 4M9 12h9" />
        </>
      );
    case "star":
      return (
        <path d="M12 4.3l2.44 4.95 5.46.79-3.95 3.85.93 5.44L12 16.66l-4.88 2.57.93-5.44-3.95-3.85 5.46-.79L12 4.3Z" />
      );
    case "sparkle": // H0-L34/N1 · scraping/metadata fetch, never a magnifying glass
      return (
        <>
          <path d="M9.5 4.5c.5 2.8 2.2 4.5 5 5-2.8.5-4.5 2.2-5 5-.5-2.8-2.2-4.5-5-5 2.8-.5 4.5-2.2 5-5Z" />
          <path d="M17.2 13.6c.3 1.6 1.3 2.6 2.9 2.9-1.6.3-2.6 1.3-2.9 2.9-.3-1.6-1.3-2.6-2.9-2.9 1.6-.3 2.6-1.3 2.9-2.9Z" />
        </>
      );
    case "pin":
      return <path d="M16 3l5 5-2 1-4 4v3l-2 2-7-7 2-2h3l4-4 1-2ZM9.5 14.5 4 20" />;
    case "pencil":
      return (
        <>
          <path d="M4.5 19.5l.9-3.8L16.2 4.9a1.9 1.9 0 0 1 2.7 2.7L8.1 18.4l-3.6.9Z" />
          <path d="M14.4 6.7l2.7 2.7" />
        </>
      );
    case "move":
      return (
        <>
          <path d="M3 7C3 6.46957 3.21071 5.96086 3.58579 5.58579C3.96086 5.21071 4.46957 5 5 5H9L11 7H19C19.5304 7 20.0391 7.21071 20.4142 7.58579C20.7893 7.96086 21 8.46957 21 9V17C21 17.5304 20.7893 18.0391 20.4142 18.4142C20.0391 18.7893 19.5304 19 19 19H5C4.46957 19 3.96086 18.7893 3.58579 18.4142C3.21071 18.0391 3 17.5304 3 17V7Z" />
          <path d="M9.5 13.5h5M12.5 11.5l2 2-2 2" />
        </>
      );
    case "copy":
      return (
        <>
          <rect x="9" y="9" width="11" height="11" rx="2" />
          <path d="M5 15H4a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1h10a1 1 0 0 1 1 1v1" />
        </>
      );
    case "trash":
      return (
        <>
          <path d="M4 7h16" />
          <path d="M9 7V5h6v2" />
          <path d="M6 7l1 13h10l1-13" />
          <path d="M10 11v5M14 11v5" />
        </>
      );
    case "plus":
      return <path d="M12 5v14M5 12h14" />;
    case "x":
      return <path d="M6 6l12 12M18 6L6 18" />;
    case "restore":
      return <path d="M4.5 10a8 8 0 1 0 1.8-5M4.5 4.5V10H10" />;
    case "chevron-left":
      return <path d="M14.5 6.5L9 12l5.5 5.5" />;
    case "chevron-up":
      return <path d="M6.5 14.5L12 9l5.5 5.5" />;
    case "rotate-cw":
      return (
        <>
          <path d="M20 5v5h-5" />
          <path d="M19.5 10a8 8 0 1 0-1.9 7.6" />
        </>
      );
    case "info":
      return (
        <>
          <circle cx="12" cy="12" r="9" />
          <path d="M12 11v5M12 8h.01" />
        </>
      );
    case "maximize":
      return (
        <>
          <path d="M4 9V4h5M20 9V4h-5M4 15v5h5M20 15v5h-5" />
        </>
      );
    case "search": // Figma 2:5 · 24×24 wireframe, 1.8 px round strokes
      return (
        <>
          <circle cx="10.8" cy="10.8" r="6.2" />
          <path d="M15.4 15.4L20 20" />
        </>
      );
    case "link":
      return <path d="M10 14a5 5 0 0 0 7.1 0l2.4-2.4a5 5 0 0 0-7.1-7.1L11 6M14 10a5 5 0 0 0-7.1 0l-2.4 2.4a5 5 0 0 0 7.1 7.1L13 18" />;
    case "unlink":
      return <path d="M18.84 12.25l1.72-1.72a5 5 0 0 0-7.07-7.07l-1.72 1.72M5.16 11.75l-1.72 1.72a5 5 0 0 0 7.07 7.07l1.72-1.72M2 2l20 20" />;
    case "settings":
      return (
        <>
          <circle cx="12" cy="12" r="3" />
          <path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 0 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 0 1-4 0v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 0 1-2.83-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 0 1 0-4h.09A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 0 1 2.83-2.83l.06.06a1.65 1.65 0 0 0 1.82.33H9a1.65 1.65 0 0 0 1-1.51V3a2 2 0 0 1 4 0v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 0 1 2.83 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82V9a1.65 1.65 0 0 0 1.51 1H21a2 2 0 0 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1Z" />
        </>
      );
    case "user":
      return (
        <>
          <circle cx="12" cy="8" r="4" />
          <path d="M4.5 20a7.5 7.5 0 0 1 15 0" />
        </>
      );
    case "lock":
      return (
        <>
          <rect x="5" y="11" width="14" height="9" rx="2" />
          <path d="M8 11V7a4 4 0 0 1 8 0v4" />
        </>
      );
    case "phone":
      return (
        <>
          <rect x="7" y="3" width="10" height="18" rx="2" />
          <path d="M11 17.5h2" />
        </>
      );
    case "mail":
      return (
        <>
          <rect x="3" y="5" width="18" height="14" rx="2" />
          <path d="M4 7l8 6 8-6" />
        </>
      );
    case "globe":
      return (
        <>
          <circle cx="12" cy="12" r="9" />
          <path d="M3 12h18M12 3a14 14 0 0 1 0 18M12 3a14 14 0 0 0 0 18" />
        </>
      );
    case "key":
      return (
        <>
          <circle cx="8" cy="15" r="4" />
          <path d="M11 12l8-8M16 7l2 2M14 9l2 2" />
        </>
      );
    case "captions":
      return (
        <>
          <rect x="3" y="5" width="18" height="14" rx="2.5" />
          <path d="M7 13h4M13 13h4M7 10h2M11 10h6" />
        </>
      );
    case "skip-back":
      return (
        <>
          <path d="M6 6v12" />
          <path d="M18 6.5v11L9.5 12z" fill="currentColor" stroke="none" />
        </>
      );
    case "skip-forward":
      return (
        <>
          <path d="M18 6v12" />
          <path d="M6 6.5v11L14.5 12z" fill="currentColor" stroke="none" />
        </>
      );
    case "external-link":
      return (
        <>
          <path d="M15 4h5v5" />
          <path d="M10 14L20 4" />
          <path d="M19 13v5a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V7a2 2 0 0 1 2-2h5" />
        </>
      );
    case "minimize":
      return <path d="M8 4v4H4M16 4v4h4M8 20v-4H4M16 20v-4h4" />;
    case "volume-muted":
      return (
        <>
          <path d="M5 10h4l5-4v12l-5-4H5z" />
          <path d="m17 10 4 4m0-4-4 4" />
        </>
      );
    case "volume-low":
      return (
        <>
          <path d="M5 10h4l5-4v12l-5-4H5z" />
          <path d="M17 10.5a4 4 0 0 1 0 3" />
        </>
      );
    case "volume-high":
      return (
        <>
          <path d="M5 10h4l5-4v12l-5-4H5z" />
          <path d="M17 8a7 7 0 0 1 0 8m3-11a11 11 0 0 1 0 14" />
        </>
      );
    case "google":
      return (
        <g transform="scale(0.5)">
          <path fill="#4285F4" stroke="none" d="M45.12 24.5c0-1.56-.14-3.06-.4-4.5H24v8.51h11.84c-.51 2.75-2.06 5.08-4.39 6.64v5.52h7.11c4.16-3.83 6.56-9.47 6.56-16.17z" />
          <path fill="#34A853" stroke="none" d="M24 46c5.94 0 10.92-1.97 14.56-5.33l-7.11-5.52c-1.97 1.32-4.49 2.1-7.45 2.1-5.73 0-10.58-3.87-12.31-9.07H4.34v5.7C7.96 41.07 15.4 46 24 46z" />
          <path fill="#FBBC05" stroke="none" d="M11.69 28.18C11.25 26.86 11 25.45 11 24s.25-2.86.69-4.18v-5.7H4.34C2.85 17.09 2 20.45 2 24s.85 6.91 2.34 9.88l7.35-5.7z" />
          <path fill="#EA4335" stroke="none" d="M24 10.75c3.23 0 6.13 1.11 8.41 3.29l6.31-6.31C34.91 4.18 29.93 2 24 2 15.4 2 7.96 6.93 4.34 14.12l7.35 5.7c1.73-5.2 6.58-9.07 12.31-9.07z" />
        </g>
      );
    case "facebook":
      return (
        <path
          fill="currentColor"
          stroke="none"
          d="M13.5 21.9V13h2.9l.5-3.4h-3.4V7.5c0-1 .3-1.7 1.7-1.7h1.9V2.7c-.3 0-1.5-.2-2.9-.2-2.9 0-4.8 1.7-4.8 4.9v2.2H7V13h2.5v8.9h4z"
        />
      );
    case "apple":
      return (
        <path
          fill="currentColor"
          stroke="none"
          d="M16.4 12.7c0-2.6 2.1-3.8 2.2-3.9-1.2-1.7-3-2-3.7-2-1.6-.1-3 .9-3.8.9s-2-.9-3.4-.9c-1.7 0-3.3 1-4.2 2.6-1.8 3.1-.5 7.7 1.3 10.2.9 1.2 1.9 2.6 3.2 2.6 1.3 0 1.8-.8 3.3-.8s2 .8 3.4.8 2.2-1.2 3-2.5c1-1.4 1.3-2.8 1.4-2.9 0 0-2.6-1-2.7-4.1zM13.9 4.6c.7-.8 1.1-2 1-3.1-1 0-2.1.7-2.8 1.5-.6.7-1.1 1.9-1 3 1.1.1 2.2-.6 2.8-1.4z"
        />
      );
    case "qr-code":
      return (
        <>
          <rect x="4" y="4" width="6" height="6" rx="1" />
          <rect x="14" y="4" width="6" height="6" rx="1" />
          <rect x="4" y="14" width="6" height="6" rx="1" />
          <path d="M14 14h2v2h-2zM18 14h2v2h-2zM14 18h2v2h-2zM18 18h2v2h-2z" fill="currentColor" stroke="none" />
        </>
      );
    case "eye":
      return (
        <>
          <path d="M2.5 12S6 5.5 12 5.5 21.5 12 21.5 12 18 18.5 12 18.5 2.5 12 2.5 12z" />
          <circle cx="12" cy="12" r="3" />
        </>
      );
    case "eye-off":
      return (
        <>
          <path d="M4 4l16 16" />
          <path d="M9.9 5.8A9.7 9.7 0 0 1 12 5.5c6 0 9.5 6.5 9.5 6.5a17.6 17.6 0 0 1-3 3.9M6.1 8.1A17 17 0 0 0 2.5 12S6 18.5 12 18.5c1 0 1.9-.2 2.7-.5" />
          <path d="M9.9 9.9a3 3 0 0 0 4.2 4.2" />
        </>
      );
  }
}
