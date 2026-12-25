import { useState } from "react";
import { Button, Dialog, InlineNotice } from "../../components";
import { Truncate } from "../../components/Truncate";
import { zhCN } from "../../locales/zh-CN";
import type { BatchRenameController, BatchRenameOpenRequest, BatchRenamePort } from "../../domain/batchRename";
import { RuleList } from "./components/RuleList";
import { PreviewTable } from "./components/PreviewTable";
import { ProgressView } from "./components/ProgressView";
import { useBatchRenameDraft } from "./hooks/useBatchRenameDraft";

interface BatchRenameDialogProps {
  controller: BatchRenameController;
  port: BatchRenamePort | null;
  sessionId: string | null;
}

const t = zhCN.batchRename;

export function BatchRenameDialog({ controller, port, sessionId }: BatchRenameDialogProps) {
  const request = controller.request;
  if (!request) return null;
  return (
    <Dialog open={controller.dialogOpen} ignoreChoiceEnter labelledBy="batch-rename-title" closeLabel={zhCN.common.close}
      title={<h2 id="batch-rename-title">{t.title}</h2>}
      className="mp-batch-rename"
      closeDisabled={false} onClose={controller.closeDialog}>
      {controller.progress?.running ? (
        <div className="mp-dialog-body">
          {controller.busyNotice ? <InlineNotice tone="info" fullWidth message={t.busyNotice} /> : null}
          <ProgressView progress={controller.progress} onStop={controller.stop} />
        </div>
      ) : controller.failedTargets ? (
        <FailedView controller={controller} />
      ) : (
        <DraftView controller={controller} request={request} port={port} sessionId={sessionId} />
      )}
    </Dialog>
  );
}

function FailedView({ controller }: { controller: BatchRenameController }) {
  const targets = controller.failedTargets ?? [];
  return (
    <>
      <div className="mp-dialog-body">
        <p className="mp-batch-desc">{t.failedSummary(targets.length)}</p>
        <ul className="mp-batch-failed-list">
          {targets.map((target) => (
            <li key={target.entryId}>
              <Truncate className="mp-batch-failed-name" text={target.originalName} title={target.originalName} />
              <span className="mp-batch-failed-reason">{target.error}</span>
            </li>
          ))}
        </ul>
      </div>
      <footer className="mp-dialog-footer">
        <Button variant="secondary" onClick={controller.closeDialog}>{t.cancelLabel}</Button>
        <Button data-dialog-confirm variant="primary" disabled={!targets.some((target) => target.retryable)} onClick={controller.retryFailed}>{t.retryFailedLabel}</Button>
      </footer>
    </>
  );
}

function DraftView({
  controller, request, port, sessionId,
}: { controller: BatchRenameController; request: BatchRenameOpenRequest; port: BatchRenamePort | null; sessionId: string | null }) {
  const draft = useBatchRenameDraft({ request, port, sessionId });
  const [selectedRuleId, setSelectedRuleId] = useState<string | null>(null);
  const blocked = draft.tooLarge || draft.errorCount > 0 || draft.readyCount === 0 || draft.loadingSiblings || draft.evaluatingRules;
  const problemText = draft.tooLarge
    ? t.tooManyItems
    : draft.errorCount > 0 ? t.problemCount(draft.errorCount) : t.readyCount(draft.readyCount);
  return (
    <>
      <div className="mp-dialog-body mp-batch-body">
        {draft.tooLarge ? <InlineNotice tone="warning" message={t.tooManyItems} /> : null}
        {draft.indexUnavailable ? <InlineNotice tone="warning" message={t.indexUnavailable} /> : null}
        <div className="mp-batch-presets" role="group" aria-label={t.presetsLabel}>
          <span className="mp-batch-presets-label">{t.presetsLabel}</span>
          <div className="mp-batch-presets-list">
            <Button variant="ghost" size="sm" className="mp-batch-preset-chip" onClick={() => setSelectedRuleId(draft.applyPreset("clear-brackets"))}>
              {t.presetClearBrackets}
            </Button>
            <Button variant="ghost" size="sm" className="mp-batch-preset-chip" onClick={() => setSelectedRuleId(draft.applyPreset("episode-number"))}>
              {t.presetEpisodeNumber}
            </Button>
            <Button variant="ghost" size="sm" className="mp-batch-preset-chip" onClick={() => setSelectedRuleId(draft.applyPreset("find-replace"))}>
              {t.presetFindReplace}
            </Button>
          </div>
        </div>
        <div className="mp-batch-columns">
          <RuleList rules={draft.rules} issues={draft.ruleIssues} selectedId={selectedRuleId}
            keepExtension={draft.keepExtension}
            onSelect={(id) => setSelectedRuleId((current) => (current === id ? null : id))}
            onAdd={(kind) => {
              const id = draft.addRule(kind);
              if (id) setSelectedRuleId(id);
            }}
            onMove={draft.moveRule} onReorder={draft.reorderRule} onRemove={draft.removeRule} onUpdate={draft.updateRule}
            onKeepExtension={draft.setKeepExtension} />
          <PreviewTable
            rows={draft.rows}
            excludedIds={draft.excludedIds}
            onToggleExclude={draft.toggleExclude}
            onEditManualName={draft.setManualName}
            onMove={draft.moveEntry}
            onReorder={draft.reorderEntry}
          />
        </div>
      </div>
      <footer className="mp-dialog-footer mp-batch-footer">
        <span className={`mp-batch-problem${draft.errorCount > 0 || draft.tooLarge ? " is-error" : ""}`} role="status">
          {problemText}
        </span>
        <Button variant="secondary" onClick={controller.closeDialog}>{t.cancelLabel}</Button>
        <Button data-dialog-confirm variant="primary" disabled={blocked} onClick={() => controller.startRename(draft.runItems)}>
          {t.renameCount(draft.readyCount)}
        </Button>
      </footer>
    </>
  );
}
