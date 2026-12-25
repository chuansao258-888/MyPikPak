import { Button } from "../../../components";
import { zhCN } from "../../../locales/zh-CN";

const labels = zhCN.archive;

export function ArchiveConfirmPanel({ selected, target, busy, onChangeTarget, setConfirmOpen, confirmExtract }: {
  selected: Set<string>;
  target: { id: string | null; name: string };
  busy: boolean;
  /** Left out when the server chooses the place itself. */
  onChangeTarget?: () => void;
  setConfirmOpen: (value: boolean) => void;
  confirmExtract: () => Promise<void>;
}) {
  return (
    <section className="mp-archive-confirm mp-glass-panel" aria-label={labels.confirmTitle}>
      <div className="mp-archive-confirm-copy">
        <strong>{labels.confirmTitle}</strong>
        <span>{labels.confirmSelection(selected.size)}</span>
        <small>{target.id === null ? labels.defaultDestination : labels.confirmTarget(target.name)}</small>
      </div>
      <div className="mp-archive-confirm-actions">
        {onChangeTarget ? <Button variant="secondary" disabled={busy} onClick={onChangeTarget}>{labels.changeTarget}</Button> : null}
        <Button variant="secondary" disabled={busy} onClick={() => setConfirmOpen(false)}>{labels.cancel}</Button>
        <Button variant="primary" pending={busy} disabled={busy} onClick={() => void confirmExtract()}>{labels.confirmExtract}</Button>
      </div>
    </section>
  );
}
