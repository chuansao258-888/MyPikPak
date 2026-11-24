import { Button } from "../../../components";
import type { TarTaskSnapshot } from "../../../domain/cloud";
import { zhCN } from "../../../locales/zh-CN";

interface TarTaskPanelProps {
  visibleTarTasks: TarTaskSnapshot[];
  reconcilingTarIds: Set<string>;
  canReconcile: boolean;
  onReconcileTarTask: (operationId: string) => void;
  onRemoveTarTask?: (operationId: string) => void;
}

export function TarTaskPanel({
  visibleTarTasks,
  reconcilingTarIds,
  canReconcile,
  onReconcileTarTask,
  onRemoveTarTask,
}: TarTaskPanelProps) {
  if (visibleTarTasks.length === 0) return null;
  return (
    <section className="mp-cloud-pending mp-glass-panel mp-tar-tasks" aria-label={zhCN.files.tarTaskTitle}>
      <header><h2>{zhCN.files.tarTaskTitle}</h2></header>
      <ul>
        {visibleTarTasks.map((task) => (
          <li key={task.operationId} className="mp-cloud-pending-row" data-state={task.state}>
            <span className="mp-cloud-pending-name">{task.fileName ?? zhCN.files.tarTaskFallback}</span>
            <small>{task.state === "confirmed" ? zhCN.files.tarCompleted : task.state === "failed" ? zhCN.files.tarFailed : task.state === "outcome_unknown" ? zhCN.files.tarUnknown : zhCN.files.tarRunning}</small>
            {(task.state === "pending" || task.state === "running") ? <span className="mp-progress mp-progress--indeterminate" role="progressbar" aria-label={zhCN.files.tarRunning}><span className="mp-progress-fill" /></span> : null}
            {task.state === "outcome_unknown" && canReconcile ? <Button size="sm" variant="secondary" disabled={reconcilingTarIds.has(task.operationId)} onClick={() => onReconcileTarTask(task.operationId)}>{zhCN.files.reconcileLabel}</Button> : null}
            {(task.state === "failed" || task.state === "outcome_unknown") && onRemoveTarTask ? <Button size="sm" variant="secondary" onClick={() => onRemoveTarTask(task.operationId)}>{zhCN.files.removeItemLabel}</Button> : null}
          </li>
        ))}
      </ul>
    </section>
  );
}
