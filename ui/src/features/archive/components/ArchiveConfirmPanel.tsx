import { Button, SpaceNotice, SpaceShortfallHint } from "../../../components";
import type { DriveSpaceCode } from "../../../domain/driveSpace";
import { zhCN } from "../../../locales/zh-CN";

const labels = zhCN.archive;

export function ArchiveConfirmPanel({ selected, target, busy, needBytes, spaceRefusal, onChangeTarget, setConfirmOpen, confirmExtract }: {
  selected: Set<string>;
  target: { id: string | null; name: string };
  busy: boolean;
  /** SPC-B04: the server refused the extraction with a quota code. */
  spaceRefusal?: DriveSpaceCode | null;
  /** SPC-B05: the sum of the chosen entries, null while any size is unknown. */
  needBytes: number | null;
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
        <SpaceShortfallHint needBytes={needBytes} labels={zhCN.driveSpace} />
        {spaceRefusal ? (
          <SpaceNotice code={spaceRefusal} labels={zhCN.driveSpace} fullWidth
            undone={zhCN.driveSpace.undone.extract} />
        ) : null}
      </div>
      <div className="mp-archive-confirm-actions">
        {onChangeTarget ? <Button variant="secondary" disabled={busy} onClick={onChangeTarget}>{labels.changeTarget}</Button> : null}
        <Button variant="secondary" disabled={busy} onClick={() => setConfirmOpen(false)}>{labels.cancel}</Button>
        <Button variant="primary" pending={busy} disabled={busy} onClick={() => void confirmExtract()}>{labels.confirmExtract}</Button>
      </div>
    </section>
  );
}
