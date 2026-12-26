import { ActionButton } from "../../../components/ActionButton";
import { BackButton } from "../../../components/BackButton";
import { zhCN } from "../../../locales/zh-CN";
import type { LibraryTrailCrumb, LibraryTrailTarget } from "../hooks/useWorkRoute";

/** LUR2-4/5/R15: the real path. Ancestor crumbs are links; the current level is
 *  plain text with aria-current="page". A crumb without a target (导演) is text.
 *  UI-78: the back button stands first, on the left edge of the page. */
export function LibraryTrail({ crumbs, onSelect, onBack }: {
  crumbs: readonly LibraryTrailCrumb[];
  onSelect: (target: LibraryTrailTarget) => void;
  onBack?: () => void;
}) {
  if (crumbs.length === 0) return null;
  return <>
    {onBack && <BackButton label={zhCN.common.back} onClick={onBack} />}
    <nav className="mp-lib-trail" aria-label={zhCN.library.ui.breadcrumb}>
    {crumbs.map((crumb, index) => <span key={crumb.id} className="mp-lib-trail-item">
      {index > 0 && <span className="mp-lib-trail-sep" aria-hidden="true">/</span>}
      {crumb.current
        ? <span className="mp-lib-trail-current mp-text-truncate" aria-current="page" title={crumb.label}>{crumb.label}</span>
        : crumb.target
          ? <ActionButton intent="link" className="mp-text-truncate" title={crumb.label} onClick={() => onSelect(crumb.target!)}>{crumb.label}</ActionButton>
          : <span className="mp-lib-trail-plain mp-text-truncate" title={crumb.label}>{crumb.label}</span>}
    </span>)}
    </nav>
  </>;
}
