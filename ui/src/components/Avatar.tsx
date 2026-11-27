export function Avatar({ label, size = 28 }: { label: string; size?: 28 | 44 }) {
  return <span className={`mp-avatar mp-avatar--${size}`} role="img" aria-label={label}>{label.slice(0, 1)}</span>;
}
