import { lazy, Suspense } from "react";
import { Button, Dialog, FolderPickerDialog } from "../components";
import { UploadConflictDialog } from "../features/uploads";
import type { CloudAdmissionItem, CloudTarget } from "../domain/cloud";
import type { CloudCreateSubmitLine, CloudPort } from "../features/cloud-downloads";
import { GLOBAL_DISPLAY_KEY, type DriveDisplayModesController, type DriveEntry, type DrivePort, type DrivePortError } from "../features/files";
import { ShareCreateDialog, type SharePort } from "../features/shares";
import type { SettingsPort } from "../features/settings";
import type { LibraryPort } from "../domain/library";
import type { AccountPort, AccountSummaryState } from "../features/account";
import { QuotaDialog } from "../features/account";
import { folderPickerLabels } from "../domain/folderPickerLabels";
import { zhCN } from "../locales/zh-CN";
import type { useCloudFeed } from "./hooks/useCloudFeed";
import type { useLogoutGuard } from "./hooks/useLogoutGuard";
import type { useCloseGuard } from "./hooks/useCloseGuard";
import type { usePreferences } from "./hooks/usePreferences";
import type { useUploadFlow } from "./hooks/useUploadFlow";
import type { AppRoute } from "./routes";
import type { useQuotaDialog } from "./hooks/useQuotaDialog";

// FE-P2-04: dialogs that are not needed for first paint load on demand.
// ShareCreateDialog stays eager because a synchronous unit test asserts its
// initial render (fe-audit-nav-bugs FE-NAV-01); the rest are lazy.
import { AccountDialog } from "../features/account";
const CloudCreateDialog = lazy(() => import("../features/cloud-downloads").then((m) => ({ default: m.CloudCreateDialog })));
const SettingsModal = lazy(() => import("../features/settings").then((m) => ({ default: m.SettingsModal })));
const UploadConfirmDialog = lazy(() => import("../features/uploads").then((m) => ({ default: m.UploadConfirmDialog })));

const uploadLabels = zhCN.uploads;
const uploadPickerLabels = folderPickerLabels(zhCN.files, {
  title: uploadLabels.chooseTarget,
  confirmLabel: uploadLabels.useTarget,
  rootLabel: uploadLabels.root,
  cancelLabel: uploadLabels.cancel,
});

export interface WorkspaceDialogsProps {
  activePage: AppRoute;
  sessionId: string;
  accountLabel: string;
  now?: () => Date;
  drivePort: DrivePort;
  sharePort?: SharePort;
  shareRequest: { sessionId: string; entries: DriveEntry[]; origin: HTMLElement | null } | null;
  onCloseShareRequest: () => void;
  onContentRevision: () => void;
  onSessionChanged: (error: DrivePortError, expectedSessionId: string) => void;
  cloudPort?: CloudPort;
  canCreateCloud: boolean;
  canReconcileCloud: boolean;
  settingsPort?: SettingsPort;
  libraryPort?: LibraryPort;
  accountPort?: AccountPort;
  accountSummaryState: AccountSummaryState;
  preferences: ReturnType<typeof usePreferences>;
  displayModes?: DriveDisplayModesController;
  upload: ReturnType<typeof useUploadFlow>;
  cloud: ReturnType<typeof useCloudFeed>;
  logoutGuard: ReturnType<typeof useLogoutGuard>;
  closeGuard: ReturnType<typeof useCloseGuard>;
  quota: ReturnType<typeof useQuotaDialog>;
  onSubmitCloudLinks?: (input: { target: CloudTarget; lines: CloudCreateSubmitLine[] }) => void;
  restoredCloudCreate?: {
    recordKey: string;
    target: CloudTarget;
    lines: CloudCreateSubmitLine[];
    items: CloudAdmissionItem[];
    onClose: () => void;
    onReconcileItem: (operationId: string) => void;
  } | null;
  onFindDuplicates?: () => void;
}

export function WorkspaceDialogs({
  sessionId,
  accountLabel,
  now,
  drivePort,
  sharePort,
  shareRequest,
  onCloseShareRequest,
  onContentRevision,
  onSessionChanged,
  cloudPort,
  canCreateCloud,
  canReconcileCloud,
  settingsPort,
  libraryPort,
  accountPort,
  accountSummaryState,
  preferences,
  displayModes,
  upload,
  cloud,
  logoutGuard,
  closeGuard,
  quota,
  onSubmitCloudLinks,
  restoredCloudCreate,
  onFindDuplicates,
}: WorkspaceDialogsProps) {
  const { draft } = upload;
  const { logoutConfirm } = logoutGuard;
  const { closeConfirm } = closeGuard;

  return (
    <>
      {sharePort?.create && shareRequest?.sessionId === sessionId ? (
        <ShareCreateDialog
          key={`${sessionId}:share-create`}
          entries={shareRequest.entries}
          sessionId={sessionId}
          port={sharePort}
          now={now}
          originElement={shareRequest.origin}
          onClose={onCloseShareRequest}
          onChanged={onContentRevision}
          onSessionChanged={onSessionChanged}
        />
      ) : null}
      {draft ? (
        <Suspense fallback={null}><UploadConfirmDialog
          candidates={draft.candidates}
          target={draft.target}
          busy={upload.uploadBusy}
          hidden={upload.choosingUploadTarget}
          error={upload.uploadError}
          admission={upload.uploadAdmission}
          large={draft.large}
          freeSpaceBytes={accountSummaryState.summary?.quota?.storage
            ? Math.max(0, accountSummaryState.summary.quota.storage.totalBytes - accountSummaryState.summary.quota.storage.usedBytes)
            : null}
          chooseTarget={drivePort.listFolders ? (origin) => {
            upload.setUploadTargetOrigin(origin);
            upload.setChoosingUploadTarget(true);
          } : undefined}
          onPick={(mode) => void upload.pickUpload(mode)}
          onRemove={(id) => {
            upload.setUploadDraft({ ...draft, requestId: undefined, candidates: draft.candidates.filter((item) => item.sourceGrantId !== id) });
            upload.setUploadAdmission(null);
          }}
          originElement={null}
          onClose={upload.closeUpload}
          onConfirm={() => void upload.confirmUpload()}
        /></Suspense>
      ) : null}
      {upload.uploadConflict ? (
        <UploadConflictDialog
          open
          name={upload.uploadConflict.collisions[0]?.displayName ?? ""}
          count={upload.uploadConflict.collisions.length}
          onCancel={() => upload.resolveUploadConflict("cancel")}
          onKeepBoth={() => upload.resolveUploadConflict("keepBoth")}
          onSkip={() => upload.resolveUploadConflict("skip")}
        />
      ) : null}
      {draft && drivePort.listFolders && upload.choosingUploadTarget ? (
        <FolderPickerDialog
          open
          mode="copy"
          sourceIds={[]}
          sessionId={sessionId}
          labels={uploadPickerLabels}
          listFolders={drivePort.listFolders}
          originElement={upload.uploadTargetOrigin}
          onClose={() => upload.setChoosingUploadTarget(false)}
          onConfirm={(target) => {
            upload.setUploadDraft({ ...draft, target, requestId: undefined });
            upload.setUploadAdmission(null);
            upload.setUploadTargetOrigin(null);
            upload.setChoosingUploadTarget(false);
          }}
        />
      ) : null}
      {restoredCloudCreate && cloudPort && canCreateCloud ? (
        <Suspense fallback={null}><CloudCreateDialog
          key={restoredCloudCreate.recordKey}
          sessionId={sessionId}
          port={cloudPort}
          target={restoredCloudCreate.target}
          listFolders={drivePort.listFolders}
          canReconcile={canReconcileCloud}
          originElement={null}
          initialState={{ lines: restoredCloudCreate.lines, items: restoredCloudCreate.items }}
          onSubmitLinks={(input) => {
            restoredCloudCreate.onClose();
            onSubmitCloudLinks?.(input);
          }}
          onReconcileItem={restoredCloudCreate.onReconcileItem}
          onClose={restoredCloudCreate.onClose}
          onCreated={() => cloud.setCloudRefreshToken((n) => n + 1)}
          onOpenTasks={(taskIds, filter) => {
            restoredCloudCreate.onClose();
            if (filter) cloud.openCloudTasks(filter);
            else cloud.openAddedTasks(taskIds);
          }}
          onTargetChange={cloud.setCloudTarget}
          onSessionChanged={onSessionChanged}
        /></Suspense>
      ) : cloud.cloudCreateOpen && cloudPort && canCreateCloud ? (
        <Suspense fallback={null}><CloudCreateDialog
          key={`${sessionId}:cloud-create`}
          sessionId={sessionId}
          port={cloudPort}
          target={cloud.cloudTarget}
          listFolders={drivePort.listFolders}
          canReconcile={canReconcileCloud}
          originElement={cloud.cloudCreateOrigin}
          externalGrants={cloud.cloudExternalGrants}
          onSubmitLinks={onSubmitCloudLinks}
          onClose={() => cloud.setCloudCreateOpen(false)}
          onCreated={() => cloud.setCloudRefreshToken((n) => n + 1)}
          onOpenTasks={(taskIds, filter) => {
            cloud.setCloudCreateOpen(false);
            if (filter) cloud.openCloudTasks(filter);
            else cloud.openAddedTasks(taskIds);
          }}
          onTargetChange={cloud.setCloudTarget}
          onSessionChanged={onSessionChanged}
        /></Suspense>
      ) : null}
      {logoutConfirm ? (
        <Dialog
          open
          labelledBy="mp-logout-confirm-title"
          className="mp-logout-confirm mp-dialog-panel--alert"
          originElement={logoutGuard.logoutOrigin}
          closeDisabled={logoutGuard.logoutRereading}
          dismissOnMask={!logoutGuard.logoutRereading}
          onClose={logoutGuard.cancelLogout}
        >
          <header className="mp-dialog-header">
            <h2 id="mp-logout-confirm-title">
              {logoutConfirm.kind === "unknown" ? zhCN.logout.unknownTitle : zhCN.logout.title}
            </h2>
          </header>
          <div className="mp-dialog-body">
            <p className="mp-dialog-desc">
              {logoutConfirm.kind === "unknown"
                ? zhCN.logout.unknownBody
                : (logoutConfirm.count ?? 0) > 0
                  ? zhCN.logout.confirmBody(logoutConfirm.count ?? 0)
                  : zhCN.logout.confirmBodyZero}
            </p>
          </div>
          <footer className="mp-dialog-footer">
            <Button variant="secondary" disabled={logoutGuard.logoutRereading} onClick={logoutGuard.cancelLogout}>{zhCN.logout.cancel}</Button>
            {logoutConfirm.kind === "unknown" ? (
              <Button data-dialog-confirm variant="primary" disabled={logoutGuard.logoutRereading} onClick={logoutGuard.confirmUnknownLogout}>{zhCN.logout.exitAnyway}</Button>
            ) : (
              <Button data-dialog-confirm variant="primary" disabled={logoutGuard.logoutRereading} onClick={logoutGuard.confirmLogout}>{zhCN.logout.confirm}</Button>
            )}
          </footer>
        </Dialog>
      ) : null}
      {closeConfirm ? (
        <Dialog
          open
          labelledBy="mp-window-close-title"
          className="mp-logout-confirm mp-dialog-panel--alert"
          originElement={null}
          closeDisabled={closeGuard.rereading}
          dismissOnMask={!closeGuard.rereading}
          onClose={closeGuard.cancelClose}
        >
          <header className="mp-dialog-header"><h2 id="mp-window-close-title">{zhCN.window.title}</h2></header>
          <div className="mp-dialog-body"><p className="mp-dialog-desc">
            {closeConfirm.kind === "unknown" ? zhCN.window.unknownBody : zhCN.window.body(closeConfirm.activeCount)}
          </p></div>
          <footer className="mp-dialog-footer">
            <Button variant="secondary" disabled={closeGuard.rereading} onClick={closeGuard.cancelClose}>{zhCN.window.cancel}</Button>
            <Button data-dialog-confirm variant="primary" className="mp-btn-danger-solid" disabled={closeGuard.rereading} onClick={closeGuard.confirmClose}>{zhCN.window.confirm}</Button>
          </footer>
        </Dialog>
      ) : null}
      {settingsPort && preferences.settingsOpen ? (
        <Suspense fallback={null}><SettingsModal
          open
          port={settingsPort}
          libraryPort={libraryPort}
          sessionId={sessionId}
          settings={preferences.settings}
          orderSettingGlobal={displayModes?.resolve(GLOBAL_DISPLAY_KEY).orderSettingGlobal ?? false}
          viewSettingGlobal={displayModes?.resolve(GLOBAL_DISPLAY_KEY).viewSettingGlobal ?? false}
          onToggleOrderGlobal={displayModes ? () => displayModes.toggleOrderGlobal() : undefined}
          onToggleViewGlobal={displayModes ? () => displayModes.toggleViewGlobal() : undefined}
          originElement={preferences.settingsOrigin}
          onClose={() => preferences.setSettingsOpen(false)}
        /></Suspense>
      ) : null}
      {accountPort && preferences.accountOpen ? (
        <AccountDialog
          open
          sessionId={sessionId}
          accountLabel={accountLabel}
          port={accountPort}
          summaryState={accountSummaryState}
          originElement={preferences.accountOrigin}
          logoutPending={logoutGuard.logoutPending}
          onClose={() => preferences.setAccountOpen(false)}
          onFindDuplicates={onFindDuplicates ? () => {
            preferences.setAccountOpen(false);
            onFindDuplicates();
          } : undefined}
          onViewQuota={quota.openQuota}
          onRequestLogout={(origin) => {
            preferences.setAccountOpen(false);
            logoutGuard.requestLogout(origin);
          }}
        />
      ) : null}
      {quota.quotaRequest ? (
        <QuotaDialog
          open
          quota={accountSummaryState.summary?.quota ?? null}
          originElement={quota.quotaRequest.origin}
          onClose={quota.closeQuota}
          onFindDuplicates={onFindDuplicates ? () => {
            quota.closeQuota();
            preferences.setAccountOpen(false);
            onFindDuplicates();
          } : undefined}
        />
      ) : null}
    </>
  );
}
