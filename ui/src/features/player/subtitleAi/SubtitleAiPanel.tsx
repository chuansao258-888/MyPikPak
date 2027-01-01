import { useEffect, useId, useRef, type ReactNode } from "react";
import { Button, Icon, ProgressBar, Select } from "../../../components";
import { InlineNotice } from "../../../components/InlineNotice";
import { formatByteProgress, formatLanguageName } from "../../../domain/format";
import { zhCN } from "../../../locales/zh-CN";
import { formatPlayerTime } from "../state/format";
import { SOURCE_LANGUAGES, TARGET_LANGUAGES, targetLanguageName } from "./languages";
import { activeRun } from "./state";
import type { SubtitleAiParts, SubtitleAiRun } from "./types";
import type { SubtitleAiController } from "./useSubtitleAi";

const copy = zhCN.player.subtitleAi;

/** Stands for 自动识别; no language has this code. */
const AUTO = "auto";

export interface SubtitleAiPanelProps {
  ai: SubtitleAiController;
  durationMs: number;
  /** SAI-R6: a video of a share has no place for the file. */
  shared: boolean;
}

// reuse-ignore: this player panel selects translation stages and composes their shared controls.
export function SubtitleAiPanel({ ai, durationMs, shared }: SubtitleAiPanelProps) {
  const rootRef = useRef<HTMLDivElement>(null);
  const running = activeRun(ai.state);
  const downloading = ai.state?.parts.status === "downloading";
  const stage = running || ai.waitingForParts ? "running" : downloading ? "downloading" : "form";

  // The pressed button is gone with its stage; the keyboard goes on at the next one.
  useEffect(() => {
    if (document.activeElement === document.body) {
      rootRef.current?.querySelector<HTMLElement>("button:not([disabled])")?.focus({ preventScroll: true });
    }
  }, [stage]);

  return (
    <div ref={rootRef} className="mp-player-ai" role="group" aria-label={copy.translate}>
      {ai.failure ? <PanelNotice message={copy.failures[ai.failure]} /> : null}
      {ai.connectionLost ? (
        <PanelNotice
          message={copy.connectionLost}
          action={<Button variant="secondary" size="sm" onClick={ai.reconnect}>{copy.retry}</Button>}
        />
      ) : null}
      {stage === "running" ? (
        <RunningStage run={running} nvidia={ai.state?.parts.nvidia ?? true} durationMs={durationMs} shared={shared} onStop={ai.stop} />
      ) : stage === "downloading" && ai.state ? (
        <DownloadingStage parts={ai.state.parts} onCancel={ai.cancelDownload} />
      ) : (
        <FormStage ai={ai} durationMs={durationMs} />
      )}
    </div>
  );
}

// reuse-ignore: this configures the shared InlineNotice for player panel errors.
function PanelNotice({ message, action }: { message: string; action?: ReactNode }) {
  return <InlineNotice className="mp-player-ai-notice" tone="error" size="sm" fullWidth message={message} action={action} />;
}

function runLabel(run: SubtitleAiRun | null, durationMs: number): string {
  if (!run || run.status === "queued") return copy.starting;
  if (run.status === "uploading") return copy.uploading;
  if (run.status === "waiting") return copy.waiting;
  if (run.doneUntilMs > 0) return copy.doneUntil(formatPlayerTime(run.doneUntilMs, durationMs));
  return run.status === "listening" ? copy.listening : copy.translating;
}

// reuse-ignore: this stage composes ProgressBar with run status, context and stop action.
function RunningStage({ run, nvidia, durationMs, shared, onStop }: {
  run: SubtitleAiRun | null;
  nvidia: boolean;
  durationMs: number;
  shared: boolean;
  onStop: () => void;
}) {
  const uploading = run?.status === "uploading";
  const counted = run !== null && !uploading && run.percent > 0;
  return (
    <>
      <div className="mp-player-ai-line" role="status">
        <span>{runLabel(run, durationMs)}</span>
        {counted ? <span>{copy.percent(Math.round(run.percent))}</span> : null}
      </div>
      <ProgressBar value={uploading ? 1 : counted ? run.percent / 100 : null} label={copy.progressLabel} />
      {run ? (
        <p className="mp-player-ai-note">
          {copy.languages(run.sourceLang && formatLanguageName(run.sourceLang), targetLanguageName(run.targetLang))}
          {shared ? copy.keptLocal : copy.savedLater}
        </p>
      ) : null}
      {run?.slow ? <p className="mp-player-ai-note">{nvidia ? copy.slow : copy.noNvidia}</p> : null}
      {uploading ? null : <Button variant="secondary" size="sm" onClick={onStop}>{copy.stop}</Button>}
    </>
  );
}

function DownloadingStage({ parts, onCancel }: { parts: SubtitleAiParts; onCancel: () => void }) {
  return (
    <>
      <div className="mp-player-ai-line">
        <span>{copy.downloading}</span>
        <span>{formatByteProgress(parts.doneBytes, parts.totalBytes)}</span>
      </div>
      <ProgressBar value={parts.totalBytes > 0 ? parts.doneBytes / parts.totalBytes : null} label={copy.downloading} />
      <p className="mp-player-ai-note">{copy.downloadNote}</p>
      <Button variant="secondary" size="sm" onClick={onCancel}>{copy.cancelDownload}</Button>
    </>
  );
}

// reuse-ignore: this stage combines language selectors, model status and run actions.
function FormStage({ ai, durationMs }: { ai: SubtitleAiController; durationMs: number }) {
  const sourceId = useId();
  const targetId = useId();
  const run = ai.state?.run ?? null;
  const parts = ai.state?.parts ?? null;
  const targets = TARGET_LANGUAGES.includes(ai.targetLang) ? TARGET_LANGUAGES : [...TARGET_LANGUAGES, ai.targetLang];
  const sameTarget = run?.targetLang === ai.targetLang;
  const startLabel = sameTarget && run.status === "stopped" ? copy.resume
    : sameTarget && run.status === "done" ? copy.again
      : copy.start;
  return (
    <>
      {run ? <LastRun run={run} ai={ai} durationMs={durationMs} /> : null}
      {parts?.status === "failed" ? (
        <PanelNotice
          message={copy.partsErrors[parts.error ?? "unknown"]}
          action={<Button variant="secondary" size="sm" onClick={ai.retryDownload}>{copy.retry}</Button>}
        />
      ) : null}
      <div className="mp-player-ai-langs">
        <div className="mp-player-ai-lang">
          <label htmlFor={sourceId} className="mp-player-field-label">{copy.source}</label>
          <div className="mp-player-ai-select">
            <Select id={sourceId} size="xs" value={ai.sourceLang ?? AUTO}
              onChange={(code) => ai.setSourceLang(code === AUTO ? null : code)}>
              <option value={AUTO}>{copy.sourceAuto}</option>
              {SOURCE_LANGUAGES.map((code) => <option key={code} value={code}>{formatLanguageName(code)}</option>)}
            </Select>
          </div>
        </div>
        <div className="mp-player-ai-lang">
          <label htmlFor={targetId} className="mp-player-field-label">{copy.target}</label>
          <div className="mp-player-ai-select">
            <Select id={targetId} size="xs" value={ai.targetLang} onChange={ai.setTargetLang}>
              {targets.map((code) => <option key={code} value={code}>{targetLanguageName(code)}</option>)}
            </Select>
          </div>
        </div>
      </div>
      {!parts || parts.status === "checking" ? (
        ai.connectionLost ? null : <p className="mp-player-ai-note" role="status">{copy.partsChecking}</p>
      ) : parts.status === "ready" ? (
        <span className="mp-player-ai-check">
          <Icon name="check" size={14} />
          {parts.items.some((part) => part.custom) ? copy.partsCustom : copy.partsReady}
        </span>
      ) : null}
      <Button variant="primary" size="sm" onClick={ai.start}>{startLabel}</Button>
      <p className="mp-player-ai-note">{copy.startNote}</p>
      {parts && parts.status !== "checking" && !parts.nvidia ? <p className="mp-player-ai-note">{copy.noNvidia}</p> : null}
    </>
  );
}

/** How the last run of this video ended. */
// reuse-ignore: this selects the completed, stopped or failed run presentation and uses the shared notice.
function LastRun({ run, ai, durationMs }: { run: SubtitleAiRun; ai: SubtitleAiController; durationMs: number }) {
  if (run.status === "done") {
    return (
      <div role="status">
        <span className="mp-player-ai-check"><Icon name="check" size={14} />{copy.done}</span>
        <p className="mp-player-ai-note">{run.fileName ? copy.doneFile(run.fileName) : copy.doneLocal}</p>
      </div>
    );
  }
  if (run.status === "stopped") {
    return (
      <p className="mp-player-ai-note" role="status">
        {run.doneUntilMs > 0 ? copy.stopped(formatPlayerTime(run.doneUntilMs, durationMs)) : copy.stoppedEarly}
      </p>
    );
  }
  if (run.status !== "failed") return null;
  const battery = run.error === "battery";
  return (
    <PanelNotice
      message={copy.runErrors[run.error ?? "unknown"]}
      action={(
        <Button variant="secondary" size="sm"
          onClick={() => (run.error === "upload" ? ai.retryUpload(run) : ai.restart(run, battery))}>
          {battery ? copy.anyway : copy.retry}
        </Button>
      )}
    />
  );
}
