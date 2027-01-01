import { useCallback, useEffect, useRef, useState } from "react";
import { DEFAULT_TARGET_LANGUAGE } from "./languages";
import {
  activeRun, CANCEL_DOWNLOAD_PRESS, downloadPress, retryPress, startPress, STOP_PRESS,
} from "./state";
import type { SubtitleAiFolder, SubtitleAiRequest, SubtitleAiRun, SubtitleAiState } from "./types";
import { useSubtitleAiState, type SubtitleAiSession } from "./useSubtitleAiState";

export type SubtitleTabView = "choose" | "translate";
export type SubtitleAiFailure = "start" | "stop" | "retry" | "download" | "cancelDownload";
export type SubtitleAiPickFailure = "file" | "folder";

export interface SubtitleAiDialogState {
  /** The start that asked for the parts. */
  request: SubtitleAiRequest;
  /** Another place for the download, chosen in the dialog. */
  folder: SubtitleAiFolder | null;
  failure: SubtitleAiPickFailure | null;
}

export interface UseSubtitleAiOptions extends SubtitleAiSession {
  /** The subtitle tab is on the screen. */
  tabVisible: boolean;
  /** The dialog takes the place of the panel. */
  onDialogOpen: () => void;
  /** A failure nobody can see in the panel goes to the player's own notice; null takes it back. */
  onHiddenFailure: (failure: SubtitleAiFailure | null) => void;
}

export interface SubtitleAiController {
  available: boolean;
  state: SubtitleAiState | null;
  connectionLost: boolean;
  reconnect: () => void;
  view: SubtitleTabView;
  setView: (view: SubtitleTabView) => void;
  /** Opens on 「AI 翻译」 while a run or a download of this video goes on (SAI-R12). */
  chooseViewForOpening: () => void;
  sourceLang: string | null;
  targetLang: string;
  setSourceLang: (code: string | null) => void;
  setTargetLang: (code: string) => void;
  /** 「开始翻译」 was pressed while the files are still being looked for. */
  waitingForParts: boolean;
  failure: SubtitleAiFailure | null;
  start: () => void;
  /** Starts the failed run again; `ignoreBattery` is 「仍然开始」. */
  restart: (run: SubtitleAiRun, ignoreBattery: boolean) => void;
  retryUpload: (run: SubtitleAiRun) => void;
  stop: () => void;
  retryDownload: () => void;
  cancelDownload: () => void;
  dialog: SubtitleAiDialogState | null;
  closeDialog: () => void;
  confirmDownload: () => void;
  pickFile: () => void;
  pickFolder: () => void;
}

/** 「开始翻译」 pressed while the parts are still being looked up. */
interface WaitingStart {
  entryId: string | null;
  request: SubtitleAiRequest;
}

// reuse-ignore: this hook coordinates subtitle state and commands; Dialog renders an overlay.
export function useSubtitleAi(options: UseSubtitleAiOptions): SubtitleAiController {
  const { port, entryId, tabVisible } = options;
  const latest = useRef(options);
  latest.current = options;
  const { state, connectionLost, reconnect, call, press } = useSubtitleAiState(options);
  const [chosenView, setChosenView] = useState<SubtitleTabView | null>(null);
  const [sourceLang, setSourceLang] = useState<string | null>(null);
  const [pickedTarget, setPickedTarget] = useState<string | null>(null);
  const [failure, setFailure] = useState<SubtitleAiFailure | null>(null);
  const [waiting, setWaiting] = useState<WaitingStart | null>(null);
  const [dialog, setDialog] = useState<SubtitleAiDialogState | null>(null);
  const picking = useRef(false);

  const run = state?.run ?? null;
  const parts = state?.parts ?? null;
  const targetLang = pickedTarget ?? state?.target ?? DEFAULT_TARGET_LANGUAGE;
  const view: SubtitleTabView = port ? chosenView ?? "choose" : "choose";
  const panelVisible = tabVisible && view === "translate";
  const panelVisibleRef = useRef(panelVisible);
  panelVisibleRef.current = panelVisible;

  const report = useCallback((next: SubtitleAiFailure | null) => {
    setFailure(next);
    if (next === null || !panelVisibleRef.current) latest.current.onHiddenFailure(next);
  }, []);

  useEffect(() => setFailure(null), [entryId]);

  const openDialog = useCallback((request: SubtitleAiRequest) => {
    setDialog({ request, folder: null, failure: null });
    latest.current.onDialogOpen();
  }, []);

  const sendStart = useCallback((request: SubtitleAiRequest) => {
    press(startPress(run, request), (target, input) => target.start({ ...input, ...request }), () => report("start"));
  }, [press, report, run]);

  const begin = (request: SubtitleAiRequest) => {
    report(null);
    if (parts?.status === "ready") sendStart(request);
    else if (parts?.status === "missing" || parts?.status === "failed") openDialog(request);
    else setWaiting({ entryId, request });
  };

  const request = (ignoreBattery = false): SubtitleAiRequest => ({ sourceLang, targetLang, ignoreBattery });

  // SAI-R2: the backend starts the run after the download, also when the player is closed by then.
  const sendDownload = (folder: SubtitleAiFolder | null, thenStart: SubtitleAiRequest) => {
    if (!parts) return;
    report(null);
    press(
      downloadPress(parts, folder?.folder ?? parts.folder),
      (target, input) => target.download({ ...input, folderGrant: folder?.folderGrant ?? null, thenStart }),
      () => report("download"),
    );
  };

  // SAI-R3: a start pressed during the lookup goes on by itself, but only for the video it was pressed on.
  const partsStatus = parts?.status;
  useEffect(() => {
    if (!waiting) return;
    const sameVideo = waiting.entryId === entryId;
    if (sameVideo && (partsStatus === undefined || partsStatus === "checking")) return;
    setWaiting(null);
    if (!sameVideo) return;
    if (partsStatus === "ready") sendStart(waiting.request);
    else if (partsStatus !== "downloading") openDialog(waiting.request);
  }, [entryId, openDialog, partsStatus, sendStart, waiting]);

  // The picked file was the last missing part: the press on 「开始翻译」 goes on without a download.
  useEffect(() => {
    if (!dialog || partsStatus !== "ready") return;
    setDialog(null);
    sendStart(dialog.request);
  }, [dialog, partsStatus, sendStart]);

  // SAI-R4: a download that breaks off while nobody looks at the panel is told in the player.
  const previousParts = useRef(partsStatus);
  useEffect(() => {
    const before = previousParts.current;
    previousParts.current = partsStatus;
    if (before === "downloading" && partsStatus === "failed" && !panelVisibleRef.current) {
      latest.current.onHiddenFailure("download");
    }
  }, [partsStatus]);

  const goingOn = activeRun(state) !== null || partsStatus === "downloading";
  const chooseViewForOpening = useCallback(() => {
    if (goingOn) setChosenView((current) => current ?? "translate");
  }, [goingOn]);

  const pick = useCallback(<T,>(
    open: Parameters<typeof call<T>>[0],
    onAnswer: (value: T) => void,
    kind: SubtitleAiPickFailure,
  ) => {
    if (picking.current) return;
    setDialog((current) => current && { ...current, failure: null });
    call(
      (target, input) => {
        picking.current = true;
        return open(target, input).finally(() => { picking.current = false; });
      },
      onAnswer,
      () => setDialog((current) => current && { ...current, failure: kind }),
    );
  }, [call]);

  return {
    available: port !== undefined,
    state,
    connectionLost,
    reconnect,
    view,
    setView: setChosenView,
    chooseViewForOpening,
    sourceLang,
    targetLang,
    setSourceLang,
    setTargetLang: setPickedTarget,
    waitingForParts: waiting !== null,
    failure,
    start: () => begin(request()),
    restart: (failed, ignoreBattery) => begin({ sourceLang, targetLang: failed.targetLang, ignoreBattery }),
    retryUpload: (failed) => {
      report(null);
      press(retryPress(failed), (target, input) => target.retry(input), () => report("retry"));
    },
    stop: () => {
      report(null);
      if (waiting) setWaiting(null);
      else press(STOP_PRESS, (target, input) => target.stop(input), () => report("stop"));
    },
    retryDownload: () => {
      // Another try cannot help there: the dialog offers another place.
      if (parts?.error === "space" || parts?.error === "folder") openDialog(request());
      else sendDownload(null, request());
    },
    cancelDownload: () => {
      report(null);
      press(CANCEL_DOWNLOAD_PRESS, (target, input) => target.cancelDownload(input), () => report("cancelDownload"));
    },
    dialog,
    closeDialog: () => setDialog(null),
    confirmDownload: () => {
      if (!dialog) return;
      setDialog(null);
      sendDownload(dialog.folder, dialog.request);
    },
    pickFile: () => pick((target, input) => target.pickFile(input), () => undefined, "file"),
    pickFolder: () => pick(
      (target, input) => target.pickFolder(input),
      (folder) => { if (folder) setDialog((current) => current && { ...current, folder }); },
      "folder",
    ),
  };
}
