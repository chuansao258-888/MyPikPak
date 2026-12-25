import { useEffect, useMemo, useState } from "react";
import { App } from "../src/app";
import { AppShell, Toast } from "../src/components";
import { ExternalSharePage } from "../src/features/shares/ExternalSharePage";
import { PlayerPage } from "../src/features/player";
import { TextReaderPage, ViewerPage } from "../src/features/viewer";
import brandMarkImg from "../src/assets/mypikpak-mark.png";
import wallpaperImg from "../src/assets/wallpaper";
import { zhCN } from "../src/locales/zh-CN";
import type { DriveListInput } from "../src/features/files";
import {
  createPreviewPlayback,
  createSyntheticHistoryPort,
  createSyntheticPlaybackPort,
  createSyntheticPlayerPorts,
  createSyntheticPorts,
  createSyntheticShare,
  createSyntheticWindowClosePort,
  isPlayerScenario,
  type PreviewAccountMode,
  type PreviewAccountQuotaHandle,
  type PreviewHistoryMode,
  type PreviewPortsOptions,
  type PreviewScenarioId,
  type PreviewSettingsMode,
  type PreviewViewerScenario,
} from "./scenarios";
import { showcaseClock } from "./scenarios/showcase";
import { parsePreviewSwitches } from "./scenarios/switches";
import "./PreviewHost.css";

const VIEWER_SCENARIOS: PreviewViewerScenario[] = [
  "viewer-image-ok", "viewer-load-fail", "viewer-single", "viewer-portrait", "viewer-boundary",
  "viewer-preview-unsupported", "viewer-text-ok", "viewer-text-truncated",
];

const HISTORY_SCENARIOS: PreviewHistoryMode[] = [
  "history-list", "history-grid", "history-empty", "history-error",
];

const VALID_SCENARIOS: PreviewScenarioId[] = [
  "normal",
  "long-title",
  "pagination",
  "auth-slow",
  "auth-launch-fail",
  "auth-storage-fail",
  "lgn-password-ok",
  "lgn-password-denied",
  "lgn-phone-ok",
  "lgn-phone-wrong-code",
  "lgn-phone-unregistered",
  "lgn-qr-success",
  "lgn-qr-expired",
  "lgn-qr-denied",
  "lgn-qr-scanned",
  "root-fail-once",
  "append-fail-once",
  "slow-travel-race",
  "details-fail-once",
  "pagination-evicted",
  "transfer-fail-once",
  "transfer-capability-off",
  "transfer-enqueue-fail",
  "transfer-dest-unavailable",
  "transfer-pick-cancel",
  "transfer-missing-file",
  "transfer-delete-fail",
  "transfer-mixed",
  "ui-active-transfers",
  "m4-writes",
  "m4-scope-change",
  "m4-create-load-fail",
  "m5a-uploads",
  "m5a-upload-recovery",
  "m5b",
  "m5c-tar",
  "large-folder",
  "m7a",
  "m7b",
  "brn",
  "quota-normal", "quota-near-full",
  "drive-events",
  "col-r10",
  "col3-cinema",
  "library",
  "showcase",
  "duplicates",
  ...VIEWER_SCENARIOS,
  ...HISTORY_SCENARIOS,
];

const geometryClock = () => new Date("2026-11-22T20:00:00+08:00");

function parseInitialParams() {
  const params = new URLSearchParams(window.location.search);
  const rawScenario = params.get("scenario") as PreviewScenarioId | null;
  const scenario: PreviewScenarioId =
    rawScenario && VALID_SCENARIOS.includes(rawScenario) ? rawScenario : "normal";
  const delayParam = params.get("delayMs");
  const delayRaw = delayParam !== null && delayParam.trim() !== "" ? Number(delayParam) : Number.NaN;
  const delayMs = Number.isFinite(delayRaw) && delayRaw >= 0 ? delayRaw : undefined;
  const facetListDelayRaw = Number(params.get("facetListDelayMs") ?? "0");
  const facetListDelayMs = Number.isFinite(facetListDelayRaw) && facetListDelayRaw > 0 ? facetListDelayRaw : undefined;
  const facetSnapshotImmediate = params.get("facetSnapshotImmediate") === "1";
  const chromeHidden = params.get("chrome") === "hidden";
  const rt = params.get("rt") === "1";
  const hc = params.get("hc") === "1";
  const rm = params.get("rm") === "1";
  const imageDelayRaw = Number(params.get("imageDelayMs") ?? "0");
  const imageDelayMs = Number.isFinite(imageDelayRaw) && imageDelayRaw > 0 ? imageDelayRaw : 0;
  const mediaDelayRaw = Number(params.get("mediaDelayMs") ?? "0");
  const mediaDelayMs = Number.isFinite(mediaDelayRaw) && mediaDelayRaw > 0 ? mediaDelayRaw : 0;
  const appendErrorRaw = params.get("appendError");
  const appendError: "network" | "decode" | "session_changed" | undefined =
    appendErrorRaw === "network" || appendErrorRaw === "decode" || appendErrorRaw === "session_changed"
      ? appendErrorRaw
      : undefined;
  const facetFailRaw = params.get("facetFail");
  const facetFail: "initial" | "append" | undefined =
    facetFailRaw === "initial" || facetFailRaw === "append" ? facetFailRaw : undefined;
  const facetPaging = params.get("facetPaging") === "contract" ? "contract" as const : undefined;
  const facetDrill = params.get("facetDrill") === "1";
  const restoreRowsRaw = Number(params.get("restoreRows") ?? "0");
  const restoreRows = Number.isFinite(restoreRowsRaw) && restoreRowsRaw > 0 ? restoreRowsRaw : undefined;
  const persistDisplayModes = params.get("persistDisplayModes") === "1";
  const writeDelayRaw = Number(params.get("writeDelayMs") ?? "0");
  const writeDelayMs = Number.isFinite(writeDelayRaw) && writeDelayRaw > 0 ? writeDelayRaw : undefined;
  const searchDelayRaw = Number(params.get("searchDelayMs") ?? "0");
  const searchDelayMs = Number.isFinite(searchDelayRaw) && searchDelayRaw > 0 ? searchDelayRaw : undefined;
  const writeFailureRaw = params.get("writeFailure");
  const writeFailure: "trash" | "rename" | "star" | "create" | undefined = writeFailureRaw === "trash" || writeFailureRaw === "rename" || writeFailureRaw === "star" || writeFailureRaw === "create"
    ? writeFailureRaw
    : undefined;
  const mediaFailParam = params.get("mediaFail");
  const mediaFail: boolean | "timeout" = mediaFailParam === "timeout" ? "timeout" : mediaFailParam === "1";
  const netSnapshotDelayRaw = Number(params.get("netSnapshotDelayMs") ?? "0");
  const netSnapshotDelayMs = Number.isFinite(netSnapshotDelayRaw) && netSnapshotDelayRaw > 0 ? netSnapshotDelayRaw : 0;
  const lupStateRaw = params.get("lupState");
  const lupState: PreviewPortsOptions["lupState"] =
    lupStateRaw === "confirm" || lupStateRaw === "running" || lupStateRaw === "slowed"
    || lupStateRaw === "offline" || lupStateRaw === "full" || lupStateRaw === "failures"
    || lupStateRaw === "done" || lupStateRaw === "scale" || lupStateRaw === "scale-failures"
      ? lupStateRaw
      : undefined;
  return { scenario, delayMs, facetListDelayMs, facetSnapshotImmediate, chromeHidden, rt, hc, rm, driveTest: params.get("driveTest") === "1",
    lupState,
    uploadMenu: params.get("uploadMenu") === "1",
    shareScenario: rawScenario as string | null, shareMode: params.get("shareMode") ?? "",
    searchPhase: params.get("searchState") ?? "",
    settingsMode: (params.get("settingsMode") ?? "default") as PreviewSettingsMode,
    accountMode: (params.get("accountMode") ?? "default") as PreviewAccountMode,
    webManagement: params.get("webManagement") !== "0",
    activeTransfers: params.get("activeTransfers") === "1",
    bubbleRows: Number(params.get("bubbleRows") ?? 0) || 0,
    mediaResolve: params.get("mediaResolve") !== "0",
    mediaPlayback: params.get("mediaPlayback") === "1",
    mediaFail,
    imageDelayMs,
    mediaDelayMs,
    appendError,
    facetFail,
    facetPaging,
    facetDrill,
    restoreRows,
    persistDisplayModes,
    cinemaLarge: params.get("cinemaLarge") === "1",
    writeDelayMs,
    searchDelayMs,
    writeFailure,
    clipboardShare: params.get("clipboardShare") ?? "",
    clipboardMagnet: params.get("clipboardMagnet") ?? "",
    linkPreview: params.get("linkPreview") ?? "",
    clipCreateFail: params.get("createFail") === "1",
    tarName: params.get("tarName") ?? "",
    netSnapshots: params.get("netSnapshots") === "1",
    netSnapshotFail: params.get("netSnapshotFail") === "1",
    netSnapshotDelayMs,
    uploadPending: params.get("uploadPending") === "1",
    switches: parsePreviewSwitches(params),
  };
}

function createDriveTest() {
  const calls: DriveListInput[] = [];
  const gets: { entryId: string; localOnly: boolean }[] = [];
  const facets: { facet: string; cursor: string | null; itemCount: number }[] = [];
  const thumbnailCalls: { entryId: string; modifiedAt?: string | null; size?: "large" }[] = [];
  const coverImageCalls: { entryId: string; modifiedAt?: string | null }[] = [];
  const cinemaRemotePages: { parentId: string; cursor: string | number | null; itemCount: number }[] = [];
  let resume: (() => void) | undefined;
  let holdNext = false;
  return {
    calls,
    gets,
    facets,
    thumbnailCalls,
    coverImageCalls,
    cinemaRemotePages,
    hold: () => { holdNext = true; },
    release: () => { resume?.(); resume = undefined; },
    async beforeList(input: DriveListInput) {
      calls.push(input);
      if (holdNext && input.cursor != null) {
        holdNext = false;
        await new Promise<void>((resolve) => { resume = resolve; });
      }
    },
  };
}

declare global {
  interface Window {
    previewDriveTest?: ReturnType<typeof createDriveTest>;
    previewShareCalls?: ReturnType<typeof createSyntheticShare>["calls"];
    previewSearchCalls?: { query: number; status: number; rebuild: number; cancel: number };
    previewWindowCloseTest?: ReturnType<typeof createSyntheticWindowClosePort>;
    previewPlaybackOpens?: { entryId: string; expectedSessionId: string }[];
    /** Set by a test: the next read of the top folder answers with something that is no page. */
    previewBreakNextRead?: boolean;
    previewDriveChangeTest?: {
      emitForRoot: () => void;
      emitForFolder?: (folderId: string) => void;
      changeCinemaFolder?: (folderId: string, change: { trashed?: boolean; parent?: string | null; name?: string }) => void;
    };
    previewAccountQuota?: PreviewAccountQuotaHandle;
  }
}

export function PreviewHost() {
  const initial = useMemo(parseInitialParams, []);
  const [scenario, setScenario] = useState<PreviewScenarioId>(initial.scenario);
  const [resetTick, setResetTick] = useState(0);
  const [chromeVisible, setChromeVisible] = useState(!initial.chromeHidden);
  const [reducedTransparency, setReducedTransparency] = useState(initial.rt);
  const [highContrast, setHighContrast] = useState(initial.hc);
  const [reducedMotion, setReducedMotion] = useState(initial.rm);
  const [externalClosed, setExternalClosed] = useState(false);
  const [externalRevision, setExternalRevision] = useState(0);
  const [externalFeedback, setExternalFeedback] = useState<{ key: number; message: string; action: { label: string; onClick: () => void } } | null>(null);
  const share = useMemo(() => createSyntheticShare(initial.shareMode, {
    netSnapshots: initial.netSnapshots,
    netSnapshotFail: initial.netSnapshotFail,
    netSnapshotDelayMs: initial.netSnapshotDelayMs,
  }, {
    delayMs: initial.switches.shareListDelayMs,
    fail: initial.switches.shareListFail,
    messageKey: "share.load_failed",
  }), [initial.shareMode, initial.netSnapshots, initial.netSnapshotFail, initial.netSnapshotDelayMs, initial.switches.shareListDelayMs, initial.switches.shareListFail]);
  const shareLifecycle = initial.shareScenario === "share-lifecycle";
  const external = initial.shareScenario === "share-external";
  const m7a = initial.scenario === "m7a";
  const m7b = initial.scenario === "m7b";
  useEffect(() => {
    if (!shareLifecycle && !external && !m7a && !m7b) return;
    window.previewShareCalls = share.calls;
    return () => { delete window.previewShareCalls; };
  }, [share, shareLifecycle, external, m7a, m7b]);

  useEffect(() => {
    const root = document.documentElement;
    if (reducedTransparency) {
      root.dataset.reducedTransparency = "true";
    } else {
      delete root.dataset.reducedTransparency;
    }
    if (highContrast) {
      root.dataset.highContrast = "true";
    } else {
      delete root.dataset.highContrast;
    }
    if (reducedMotion) {
      root.dataset.reducedMotion = "true";
    } else {
      delete root.dataset.reducedMotion;
    }
  }, [reducedTransparency, highContrast, reducedMotion]);

  const geometry = initial.chromeHidden && scenario === "normal";
  const driveTest = useMemo(() => initial.driveTest ? createDriveTest() : undefined, [initial.driveTest]);
  useEffect(() => {
    if (!driveTest) return;
    window.previewDriveTest = driveTest;
    return () => { driveTest.release(); delete window.previewDriveTest; };
  }, [driveTest]);
  const ports = useMemo(
    () => createSyntheticPorts({
      scenario, baseDelayMs: initial.delayMs, geometry, driveTest,
      facetListDelayMs: initial.facetListDelayMs,
      facetSnapshotImmediate: initial.facetSnapshotImmediate,
      searchPhase: ["active", "partial", "building", "failed", "notbuilt"].includes(initial.searchPhase)
        ? initial.searchPhase as "active" : undefined,
      settingsMode: initial.settingsMode,
      accountMode: initial.accountMode,
      webManagement: initial.webManagement,
      activeTransfers: initial.activeTransfers,
      bubbleRows: initial.bubbleRows,
      appendError: initial.appendError,
      facetFail: initial.facetFail,
      facetPaging: initial.facetPaging,
      facetDrill: initial.facetDrill,
      restoreRows: initial.restoreRows,
      cinemaLarge: initial.cinemaLarge,
      persistDisplayModes: initial.persistDisplayModes,
      writeDelayMs: initial.writeDelayMs,
      searchDelayMs: initial.searchDelayMs,
      writeFailure: initial.writeFailure,
      clipboardShare: initial.clipboardShare,
      clipboardMagnet: initial.clipboardMagnet,
      linkPreview: initial.linkPreview,
      clipCreateFail: initial.clipCreateFail,
      tarName: initial.tarName,
      netSnapshots: initial.netSnapshots,
      netSnapshotFail: initial.netSnapshotFail,
      netSnapshotDelayMs: initial.netSnapshotDelayMs,
      uploadPending: initial.uploadPending,
      lupState: initial.lupState,
      ...initial.switches,
    }),
    [scenario, resetTick, initial.delayMs, initial.facetListDelayMs, initial.facetSnapshotImmediate, geometry, driveTest, initial.searchPhase, initial.settingsMode, initial.accountMode, initial.webManagement, initial.activeTransfers, initial.bubbleRows, initial.appendError, initial.facetFail, initial.facetPaging, initial.facetDrill, initial.restoreRows, initial.persistDisplayModes, initial.writeDelayMs, initial.searchDelayMs, initial.writeFailure, initial.clipboardShare, initial.clipboardMagnet, initial.linkPreview, initial.clipCreateFail, initial.tarName, initial.netSnapshots, initial.netSnapshotFail, initial.netSnapshotDelayMs, initial.uploadPending, initial.lupState, initial.switches],
  );
  // UPL-PR-9: install the native-drop test seam for the committed ports instance.
  useEffect(() => {
    if (!ports.dropTest) return undefined;
    const seam = ports.dropTest;
    window.__mpTestUploadDrop = (arg) => seam(arg);
    return () => { delete window.__mpTestUploadDrop; };
  }, [ports]);
  useEffect(() => {
    if ((!m7a && !m7b) || !ports.searchCalls) return;
    window.previewSearchCalls = ports.searchCalls;
    return () => { delete window.previewSearchCalls; };
  }, [ports, m7a, m7b]);
  useEffect(() => {
    if (!ports.driveChangeTest) return;
    window.previewDriveChangeTest = ports.driveChangeTest;
    return () => { delete window.previewDriveChangeTest; };
  }, [ports]);
  useEffect(() => {
    if (!ports.accountQuotaTest) return;
    window.previewAccountQuota = ports.accountQuotaTest;
    return () => { delete window.previewAccountQuota; };
  }, [ports]);
  // Demo aid (?uploadMenu=1): open the upload menu once the workspace toolbar has mounted.
  useEffect(() => {
    if (!initial.uploadMenu) return;
    let cancelled = false;
    let timer: number | undefined;
    const tryOpen = () => {
      if (cancelled) return;
      const trigger = document.querySelector<HTMLButtonElement>(".mp-upload-trigger:not([disabled])");
      if (trigger) {
        trigger.click();
        return;
      }
      timer = window.setTimeout(tryOpen, 100);
    };
    tryOpen();
    return () => { cancelled = true; if (timer !== undefined) window.clearTimeout(timer); };
  }, [initial.uploadMenu, scenario, resetTick]);
  const windowClose = useMemo(() => scenario === "ui-active-transfers" ? createSyntheticWindowClosePort() : undefined, [scenario, resetTick]);
  useEffect(() => {
    if (!windowClose) return;
    window.previewWindowCloseTest = windowClose;
    return () => { delete window.previewWindowCloseTest; };
  }, [windowClose]);

  if (external && !externalClosed) {
    const back = () => setExternalClosed(true);
    return <AppShell wallpaperSrc={wallpaperImg} brandName={zhCN.brandName} brandLogoSrc={brandMarkImg}
      navAriaLabel={zhCN.shell.navAriaLabel} toolbarAriaLabel={zhCN.shell.toolbarAriaLabel}
      navItems={[{ id: "files", label: zhCN.shell.navAllFiles, icon: "grid", active: false, onSelect: back }]}
      transitionKey="share-preview">
      <div data-content-revision={externalRevision}>
        <ExternalSharePage sessionId="share-preview" shareCode="DEMO-external" port={share.port}
          listFolders={async ({ parentId }) => ({ items: parentId === null ? [{ id: "travel", name: "旅行照片" }] : [], nextCursor: null })}
          onBack={back} onContentRevision={() => setExternalRevision((n) => n + 1)}
          onPublishFeedback={(message, action) => setExternalFeedback((previous) => ({ key: (previous?.key ?? 0) + 1, message, action }))} />
      </div>
      {externalFeedback ? <Toast key={externalFeedback.key} message={externalFeedback.message}
        action={externalFeedback.action} onDone={() => setExternalFeedback(null)} /> : null}
    </AppShell>;
  }

  const isViewer = VIEWER_SCENARIOS.includes(scenario as PreviewViewerScenario);
  const isPlayer = isPlayerScenario(initial.shareScenario);
  const isHistory = HISTORY_SCENARIOS.includes(scenario as PreviewHistoryMode);
  const viewerSetup = useMemo(
    () => (isViewer ? createSyntheticPlaybackPort(scenario as PreviewViewerScenario, { imageDelayMs: initial.imageDelayMs }) : null),
    [isViewer, scenario, resetTick, initial.imageDelayMs],
  );
  const playerSetup = useMemo(
    () => (isPlayer && isPlayerScenario(initial.shareScenario) ? createSyntheticPlayerPorts(initial.shareScenario) : null),
    [isPlayer, initial.shareScenario, resetTick],
  );
  const historyPort = useMemo(
    () => initial.mediaResolve
      ? ports.historyPort ?? (isHistory
        ? createSyntheticHistoryPort(scenario as PreviewHistoryMode, undefined, {
          delayMs: initial.switches.historyListDelayMs,
          messageKey: "drive.load_failed",
        }, initial.switches.historyDeleteFailMs)
        : undefined)
      : undefined,
    [ports.historyPort, isHistory, initial.mediaResolve, scenario, resetTick, initial.switches.historyListDelayMs, initial.switches.historyDeleteFailMs],
  );
  const subtitlePreview = new URLSearchParams(window.location.search).get("subtitlePreview") === "1";
  const previewPlayback = useMemo(() => {
    if ((!isHistory && !ports.historyPort && !initial.mediaPlayback) || !initial.mediaResolve) return undefined;
    return createPreviewPlayback(initial.mediaFail, initial.mediaDelayMs, subtitlePreview);
  }, [isHistory, ports.historyPort, initial.mediaPlayback, initial.mediaResolve, initial.mediaFail, initial.mediaDelayMs, resetTick, subtitlePreview]);

  useEffect(() => {
    if (previewPlayback) {
      window.previewPlaybackOpens = previewPlayback.opens;
    } else {
      delete window.previewPlaybackOpens;
    }
  }, [previewPlayback]);

  // Pure viewport mode (?chrome=hidden): AppShell owns 100% of viewport with zero extra host DOM
  if (isPlayer && playerSetup) {
    return (
      <>
        <div className="mp-preview-player-stage-bg" aria-hidden="true" />
        <PlayerPage
          key={`${scenario}:${resetTick}`}
          port={playerSetup.playbackPort}
          playerPort={playerSetup.playerPort}
          entryId={playerSetup.initialOpened.entryId}
          sessionId="preview-session"
          initialOpened={playerSetup.initialOpened}
          initialPlayerState={playerSetup.initialPlayerState}
          portrait={playerSetup.portrait}
        />
      </>
    );
  }

  if (isViewer && viewerSetup) {
    if (scenario === "viewer-text-ok" || scenario === "viewer-text-truncated") {
      return (
        <TextReaderPage
          key={`${scenario}:${resetTick}`}
          port={viewerSetup.port}
          opened={viewerSetup.initialOpened}
          sessionId="preview-session"
          onClose={() => undefined}
        />
      );
    }
    return (
      <ViewerPage
        key={`${scenario}:${resetTick}`}
        port={viewerSetup.port}
        entryId={viewerSetup.initialEntryId}
        sessionId="preview-session"
        portrait={viewerSetup.portrait}
      />
    );
  }

  if (initial.chromeHidden) {
    return (
      <App
        key={`${scenario}:${resetTick}`}
        sessionPort={ports.sessionPort}
        drivePort={ports.drivePort}
        collectionsPort={ports.collectionsPort}
        collectionWorksPort={ports.collectionWorksPort}
        libraryPort={ports.libraryPort}
        duplicatesPort={ports.duplicatesPort}
        transferPort={ports.transferPort}
        folderJobsPort={ports.folderJobsPort}
        uploadPort={ports.uploadPort}
        dropPort={ports.dropPort}
        canDownload={ports.canDownload}
        trashPort={ports.trashPort}
        canListTrash={Boolean(ports.trashPort)}
        cloudPort={ports.cloudPort}
        canCreateCloud={ports.canCreateCloud}
        canListCloud={ports.canListCloud}
        canReconcileCloud={ports.canReconcileCloud}
        canRemoveCloud={ports.canRemoveCloud}
        archivePort={ports.archivePort}
        canArchive={ports.canArchive}
        canExtractArchive={ports.canExtractArchive}
        sharePort={shareLifecycle || m7a || m7b || scenario === "showcase" ? share.port : undefined}
        searchPort={ports.searchPort}
        settingsPort={ports.settingsPort}
        accountPort={ports.accountPort}
        tarNameManagedByServer={ports.tarNameManagedByServer}
        historyPort={historyPort}
        workspacePlayback={previewPlayback}
        now={ports.historyPort ? showcaseClock : geometry || shareLifecycle || isHistory ? geometryClock : undefined}
        windowClosePort={windowClose?.port}
      />
    );
  }

  return (
    <>
      {chromeVisible ? (
        <div className="mp-preview-host-bar" role="region" aria-label="离线预览控制">
          <span className="mp-preview-badge">离线预览</span>
          <label>
            场景：
            <select
              aria-label="预览场景"
              value={scenario}
              onChange={(e) => {
                setScenario(e.target.value as PreviewScenarioId);
                setResetTick((n) => n + 1);
              }}
            >
              <option value="normal">正常流程</option>
              <option value="pagination">分页与长路径</option>
              <option value="auth-slow">慢速授权（可取消）</option>
              <option value="auth-launch-fail">授权启动失败后重试</option>
              <option value="auth-storage-fail">会话保存失败后重试</option>
              <option value="root-fail-once">根目录首加载失败后重试</option>
              <option value="append-fail-once">续页失败后重试</option>
              <option value="details-fail-once">详情失败后重试</option>
              <option value="pagination-evicted">续页游标失效</option>
              <option value="slow-travel-race">切目录竞态（慢响应）</option>
              <option value="transfer-fail-once">下载中断失败后重试</option>
              <option value="transfer-capability-off">下载能力关闭</option>
              <option value="transfer-dest-unavailable">下载目录不可用</option>
              <option value="transfer-pick-cancel">选择目录被取消</option>
              <option value="transfer-missing-file">本地文件缺失</option>
              <option value="transfer-delete-fail">删除本地文件失败</option>
              <option value="transfer-mixed">混合任务列表</option>
              <option value="ui-active-transfers">进行中的本地传输</option>
              <option value="m4-writes">文件操作与回收站</option>
              <option value="m4-scope-change">回收站确认期间范围变化</option>
              <option value="m4-create-load-fail">新目录首次读取失败</option>
              <option value="m5a-uploads">本地上传与确认草稿</option>
              <option value="m5a-upload-recovery">上传失败恢复与核对</option>
              <option value="m5b">云下载 / 解压预览 / 悬浮球</option>
              <option value="m5c-tar">打包为 tar</option>
              <option value="large-folder">大目录（1000 项）</option>
              <option value="m7b">设置与账号</option>
              <option value="quota-normal">容量指示器 · 正常</option>
              <option value="quota-near-full">容量指示器 · 接近上限</option>
              <option value="viewer-image-ok">查看器 · 图片正常</option>
              <option value="viewer-load-fail">查看器 · 读取失败</option>
              <option value="viewer-single">查看器 · 单项</option>
              <option value="viewer-portrait">查看器 · 竖屏</option>
              <option value="viewer-boundary">查看器 · 边界</option>
              <option value="viewer-preview-unsupported">查看器 · 格式不支持</option>
              <option value="viewer-text-ok">查看器 · 文本阅读</option>
              <option value="viewer-text-truncated">查看器 · 文本截断</option>
              <option value="history-list">播放历史 · 列表</option>
              <option value="history-grid">播放历史 · 网格</option>
              <option value="history-empty">播放历史 · 空状态</option>
              <option value="history-error">播放历史 · 读取失败</option>
              <option value="col3-cinema">影库 · 海报墙</option>
              <option value="showcase">README 展示</option>
            </select>
          </label>
          <label className="mp-preview-toggle">
            <input
              type="checkbox"
              checked={reducedTransparency}
              onChange={(e) => setReducedTransparency(e.target.checked)}
            />
            <span>减少透明度</span>
          </label>
          <label className="mp-preview-toggle">
            <input
              type="checkbox"
              checked={highContrast}
              onChange={(e) => setHighContrast(e.target.checked)}
            />
            <span>提高对比度</span>
          </label>
          <label className="mp-preview-toggle">
            <input
              type="checkbox"
              checked={reducedMotion}
              onChange={(e) => setReducedMotion(e.target.checked)}
            />
            <span>减弱动效</span>
          </label>
          <button type="button" onClick={() => setResetTick((n) => n + 1)}>
            重置预览
          </button>
          <button type="button" onClick={() => setChromeVisible(false)}>
            隐藏预览条
          </button>
        </div>
      ) : (
        <button
          type="button"
          className="mp-preview-restore-pill"
          onClick={() => setChromeVisible(true)}
        >
          离线预览控制
        </button>
      )}
      <App key={`${scenario}:${resetTick}`} {...ports} canListTrash={Boolean(ports.trashPort)}
        sharePort={shareLifecycle || m7a || m7b || scenario === "showcase" ? share.port : undefined}
        tarNameManagedByServer={ports.tarNameManagedByServer}
        historyPort={historyPort}
        now={ports.historyPort ? showcaseClock : shareLifecycle || isHistory ? geometryClock : undefined}
        windowClosePort={windowClose?.port} />
    </>
  );
}
