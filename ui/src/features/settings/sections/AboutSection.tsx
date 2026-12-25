import { useRef, useState } from "react";
import { Button, Dialog, InlineNotice, Toggle } from "../../../components";
import { formatByteSize } from "../../../domain/format";
import { zhCN } from "../../../locales/zh-CN";
import type { DiagnosticsStatus, UpdateCheckResult } from "../state/types";
import { SettingRow } from "../components/SettingRow";

export interface AboutSectionProps {
  appVersion: string;
  buildChannel: string;
  canCheckUpdate: boolean;
  checkingUpdate: boolean;
  updateResult: UpdateCheckResult | null;
  onCheckUpdate: () => void;
  canOpenLogs?: boolean;
  canToggleDebugLogging?: boolean;
  diagnosticsStatus?: DiagnosticsStatus | null;
  diagnosticsBusy?: boolean;
  diagnosticsError?: string | null;
  onOpenLogsDir?: () => void;
  onToggleDebugLogging?: (enabled: boolean) => void;
  canExportDiagnostics?: boolean;
  exportingDiagnostics?: boolean;
  exportFolderLabel?: string | null;
  exportError?: string | null;
  onExportDiagnostics?: () => void;
  /** UI-35b: the local index cache group lives under 诊断与日志. */
  cacheBytes?: number | null;
  canClearCache?: boolean;
  cacheClearing?: boolean;
  cacheClearedMsg?: string | null;
  onClearCache?: () => Promise<unknown>;
}

export function AboutSection({
  appVersion,
  buildChannel,
  canCheckUpdate,
  checkingUpdate,
  updateResult,
  onCheckUpdate,
  canOpenLogs = false,
  canToggleDebugLogging = false,
  diagnosticsStatus = null,
  diagnosticsBusy = false,
  diagnosticsError = null,
  onOpenLogsDir,
  onToggleDebugLogging,
  canExportDiagnostics = false,
  exportingDiagnostics = false,
  exportFolderLabel = null,
  exportError = null,
  onExportDiagnostics,
  cacheBytes = null,
  canClearCache = false,
  cacheClearing = false,
  cacheClearedMsg = null,
  onClearCache,
}: AboutSectionProps) {
  const t = zhCN.settings.about;
  const cacheText = zhCN.settings.notifications;
  const [confirmOpen, setConfirmOpen] = useState(false);
  const triggerRef = useRef<HTMLButtonElement | null>(null);
  const showButton = canCheckUpdate && updateResult?.status !== "unavailable";
  const showDiagnostics = canOpenLogs || canToggleDebugLogging || canExportDiagnostics;

  return (
    <div className="mp-settings-section">
      <h3 className="mp-settings-group-title">{t.sectionVersion}</h3>
      <SettingRow
        title={t.appName}
        description={`${t.versionLabel}：${appVersion} · ${t.channelLabel}：${buildChannel}`}
        control={() =>
          showButton ? (
            <Button variant="secondary" size="sm" disabled={checkingUpdate} onClick={onCheckUpdate}>
              {checkingUpdate ? t.checkingUpdate : t.checkUpdate}
            </Button>
          ) : null
        }
      />
      {updateResult && updateResult.status !== "unavailable" ? (
        <div className="mp-settings-top-notice">
          <InlineNotice
            tone={updateResult.status === "error" ? "error" : "info"}
            message={
              updateResult.status === "up_to_date"
                ? t.upToDate(updateResult.currentVersion)
                : updateResult.status === "update_available"
                  ? t.updateAvailable(updateResult.latestVersion)
                  : t.updateError
            }
          />
        </div>
      ) : null}

      {showDiagnostics ? (
        <>
          <h3 className="mp-settings-group-title">{t.sectionDiagnostics}</h3>
          {canOpenLogs ? (
            <SettingRow
              title={t.openLogsTitle}
              description={t.openLogsDesc}
              control={() => (
                <Button variant="secondary" size="sm" onClick={onOpenLogsDir}>
                  {t.openLogsButton}
                </Button>
              )}
            />
          ) : null}
          {canExportDiagnostics ? (
            <SettingRow
              title={t.exportTitle}
              description={t.exportDesc}
              feedback={exportError ? { kind: "error", message: exportError } : undefined}
              persistentNotice={!exportError && exportFolderLabel ? { tone: "info", message: t.exportSuccess(exportFolderLabel) } : undefined}
              control={() => (
                <Button
                  variant="secondary"
                  size="sm"
                  disabled={exportingDiagnostics}
                  onClick={onExportDiagnostics}
                >
                  {exportingDiagnostics ? t.exportingButton : t.exportButton}
                </Button>
              )}
            />
          ) : null}
          {canToggleDebugLogging ? (
            <SettingRow
              title={t.debugLoggingTitle}
              description={t.debugLoggingDesc}
              control={(labelId) => (
                <Toggle
                  labelledBy={labelId}
                  checked={Boolean(diagnosticsStatus?.debugEnabled)}
                  busy={diagnosticsBusy}
                  onChange={(next) => onToggleDebugLogging?.(next)}
                />
              )}
            />
          ) : null}
          {diagnosticsError ? (
            <div className="mp-settings-top-notice">
              <InlineNotice tone="error" message={diagnosticsError} />
            </div>
          ) : null}
        </>
      ) : null}
      {canClearCache ? (
        <>
          <h3 className="mp-settings-group-title">{t.sectionLocalCache}</h3>
          <SettingRow
            title={cacheText.clearCacheTitle}
            description={`${cacheText.clearCacheDesc} ${cacheText.clearCacheSize(
              cacheBytes !== null
                ? formatByteSize(cacheBytes, "file", "", { unit: "MB", fractionDigits: 1 })
                : cacheText.clearCacheCalculating,
            )}`}
            persistentNotice={cacheClearedMsg ? { tone: "info", message: cacheClearedMsg } : undefined}
            control={() => (
              <Button
                variant="secondary"
                size="sm"
                disabled={cacheClearing}
                onClick={(event) => {
                  triggerRef.current = event.currentTarget;
                  setConfirmOpen(true);
                }}
              >
                {cacheText.clearCacheButton}
              </Button>
            )}
          />
        </>
      ) : null}
      <Dialog
        open={confirmOpen}
        labelledBy="mp-clear-cache-title"
        className="mp-confirm-dialog mp-dialog-panel--alert"
        originElement={triggerRef.current}
        closeDisabled={cacheClearing}
        dismissOnMask={!cacheClearing}
        onClose={() => setConfirmOpen(false)}
      >
        <header className="mp-dialog-header">
          <h2 id="mp-clear-cache-title">{cacheText.clearCacheConfirmTitle}</h2>
        </header>
        <div className="mp-dialog-body">
          <p className="mp-dialog-desc">{cacheText.clearCacheConfirmBody}</p>
        </div>
        <footer className="mp-dialog-footer">
          <Button variant="secondary" disabled={cacheClearing} onClick={() => setConfirmOpen(false)}>
            {cacheText.clearCacheCancel}
          </Button>
          <Button
            data-dialog-confirm
            variant="primary"
            pending={cacheClearing}
            onClick={() => {
              void onClearCache?.().then(() => setConfirmOpen(false));
            }}
          >
            {cacheText.clearCacheConfirmAction}
          </Button>
        </footer>
      </Dialog>
    </div>
  );
}
