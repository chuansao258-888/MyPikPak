/**
 * Preview-only URL switches for state captures: `?libraryDelayMs=…&libraryFail=works`
 * and friends. Each switch wraps one named port method so that its first answer is
 * delayed and/or fails once; the retry of the page then passes through.
 */

const LIBRARY_FAILURES = ["works", "entities", "append"] as const;
const SCRAPE_STATES = ["running", "waiting", "writing", "writeRefused", "unfinished", "space", "many", "empty", "check"] as const;

export interface PreviewSwitches {
  scrape?: (typeof SCRAPE_STATES)[number];
  site?: "closed";
  libraryDelayMs?: number;
  /** The number of example works of the library scenario instead of 40; the app reads 96 in a page. */
  libraryWorks?: number;
  /** First works page, first entity page, or first later page (with pages of 24). */
  libraryFail?: (typeof LIBRARY_FAILURES)[number];
  collectionsDelayMs?: number;
  transferListDelayMs?: number;
  transferListFail?: boolean;
  trashListDelayMs?: number;
  trashListFail?: boolean;
  shareListDelayMs?: number;
  shareListFail?: boolean;
  historyListDelayMs?: number;
  /** The first deletion waits this long and then fails. */
  historyDeleteFailMs?: number;
  /** The first save of a setting takes this long. */
  settingsSaveDelayMs?: number;
  /** CLI-R2 / SAI-R13 states of the settings dialog. */
  cliPreference?: "absent";
  saiParts?: "busy" | "none" | "absent";
  saiDeleteDelayMs?: number;
  saiDeleteFail?: boolean;
  /** SAI-R12: the notice the workspace receives after sign-in. */
  saiNotice?: "continues" | "done" | "failed";
  saiStopFail?: boolean;
  /** The membership lookups of the first import page fail after this time. */
  libraryMembersFailMs?: number;
  /** The first removal of a cloud task takes this long. */
  cloudRemoveDelayMs?: number;
  /** The first pack and the first unpack take this much longer, so the sign on the row stays in view. */
  tarDelayMs?: number;
  duplicatesDelayMs?: number;
  duplicatesFail?: boolean;
  archiveDelayMs?: number;
  archiveFail?: boolean;
  archiveEmpty?: boolean;
  /** LC-131: the extraction stands still at 33 %, stays silent like the chain route, or fails. */
  archiveRun?: "still" | "silent" | "failed";
  searchFail?: boolean;
  /** APH preview: per-actor step delay and an optional closed-door / failed run. */
  actorPhotoDelayMs?: number;
  actorPhotos?: "closed" | "failed";
  /** LIB-B29/B33 preview: per-work lookup outcome delay so early detail & background popover are observable. */
  scrapeStepDelayMs?: number;
  scrapeLastCovers?: boolean;
  /** LIB-B34..B47 preview: per-group organize delay, group count and the run's special state. */
  organizeStepDelayMs?: number;
  organizeGroups?: number;
  organizeMode?: "failed" | "rate-limited" | "undo-left" | "start-fail" | "notice";
}

function positiveMs(params: URLSearchParams, name: string): number | undefined {
  const raw = Number(params.get(name) ?? "0");
  return Number.isFinite(raw) && raw > 0 ? raw : undefined;
}

export function parsePreviewSwitches(params: URLSearchParams): PreviewSwitches {
  const libraryDelayMs = positiveMs(params, "libraryDelayMs");
  const libraryWorks = Math.trunc(Number(params.get("libraryWorks") ?? "0"));
  const libraryFail = LIBRARY_FAILURES.find((name) => name === params.get("libraryFail"));
  const collectionsDelayMs = positiveMs(params, "collectionsDelayMs");
  const transferListDelayMs = positiveMs(params, "transferListDelayMs");
  const trashListDelayMs = positiveMs(params, "trashListDelayMs");
  const shareListDelayMs = positiveMs(params, "shareListDelayMs");
  const historyListDelayMs = positiveMs(params, "historyListDelayMs");
  const historyDeleteFailMs = positiveMs(params, "historyDeleteFailMs");
  const settingsSaveDelayMs = positiveMs(params, "settingsSaveDelayMs");
  const libraryMembersFailMs = positiveMs(params, "libraryMembersFailMs");
  const cloudRemoveDelayMs = positiveMs(params, "cloudRemoveDelayMs");
  const tarDelayMs = positiveMs(params, "tarDelayMs");
  const duplicatesDelayMs = positiveMs(params, "duplicatesDelayMs");
  const archiveDelayMs = positiveMs(params, "archiveDelayMs");
  const actorPhotoDelayMs = positiveMs(params, "actorPhotoDelayMs");
  const actorPhotosRaw = params.get("actorPhotos");
  const actorPhotos = actorPhotosRaw === "closed" || actorPhotosRaw === "failed" ? actorPhotosRaw : undefined;
  const scrapeStepDelayMs = positiveMs(params, "scrapeStepDelayMs");
  const organizeStepDelayMs = positiveMs(params, "organizeStepDelayMs");
  const organizeGroups = Math.trunc(Number(params.get("organizeGroups") ?? "0"));
  const organizeModeRaw = params.get("organizeMode");
  const organizeMode = organizeModeRaw === "failed" || organizeModeRaw === "rate-limited" || organizeModeRaw === "undo-left" || organizeModeRaw === "start-fail" || organizeModeRaw === "notice"
    ? organizeModeRaw : undefined;
  const switches: PreviewSwitches = {};
  const scrape = SCRAPE_STATES.find((state) => state === params.get("scrape"));
  if (scrape) switches.scrape = scrape;
  if (params.get("site") === "closed") switches.site = "closed";
  if (libraryDelayMs !== undefined) switches.libraryDelayMs = libraryDelayMs;
  if (libraryWorks > 0) switches.libraryWorks = libraryWorks;
  if (libraryFail !== undefined) switches.libraryFail = libraryFail;
  if (collectionsDelayMs !== undefined) switches.collectionsDelayMs = collectionsDelayMs;
  if (transferListDelayMs !== undefined) switches.transferListDelayMs = transferListDelayMs;
  if (params.get("transferListFail") === "initial") switches.transferListFail = true;
  if (trashListDelayMs !== undefined) switches.trashListDelayMs = trashListDelayMs;
  if (params.get("trashListFail") === "initial") switches.trashListFail = true;
  if (shareListDelayMs !== undefined) switches.shareListDelayMs = shareListDelayMs;
  if (params.get("shareListFail") === "initial") switches.shareListFail = true;
  if (historyListDelayMs !== undefined) switches.historyListDelayMs = historyListDelayMs;
  if (historyDeleteFailMs !== undefined) switches.historyDeleteFailMs = historyDeleteFailMs;
  if (settingsSaveDelayMs !== undefined) switches.settingsSaveDelayMs = settingsSaveDelayMs;
  if (libraryMembersFailMs !== undefined) switches.libraryMembersFailMs = libraryMembersFailMs;
  if (cloudRemoveDelayMs !== undefined) switches.cloudRemoveDelayMs = cloudRemoveDelayMs;
  if (tarDelayMs !== undefined) switches.tarDelayMs = tarDelayMs;
  if (duplicatesDelayMs !== undefined) switches.duplicatesDelayMs = duplicatesDelayMs;
  if (params.get("duplicatesFail") === "1") switches.duplicatesFail = true;
  if (archiveDelayMs !== undefined) switches.archiveDelayMs = archiveDelayMs;
  if (params.get("archiveFail") === "initial") switches.archiveFail = true;
  if (params.get("archiveEmpty") === "1") switches.archiveEmpty = true;
  const archiveRun = params.get("archiveRun");
  if (archiveRun === "still" || archiveRun === "silent" || archiveRun === "failed") switches.archiveRun = archiveRun;
  if (params.get("searchFail") === "1") switches.searchFail = true;
  if (actorPhotoDelayMs !== undefined) switches.actorPhotoDelayMs = actorPhotoDelayMs;
  if (actorPhotos !== undefined) switches.actorPhotos = actorPhotos;
  if (scrapeStepDelayMs !== undefined) switches.scrapeStepDelayMs = scrapeStepDelayMs;
  if (params.get("scrapeLastCovers") === "1") switches.scrapeLastCovers = true;
  if (organizeStepDelayMs !== undefined) switches.organizeStepDelayMs = organizeStepDelayMs;
  if (organizeGroups > 0) switches.organizeGroups = organizeGroups;
  if (organizeMode !== undefined) switches.organizeMode = organizeMode;
  if (params.get("cliPreference") === "absent") switches.cliPreference = "absent";
  const saiParts = params.get("saiParts");
  if (saiParts === "busy" || saiParts === "none" || saiParts === "absent") switches.saiParts = saiParts;
  const saiDeleteDelayMs = positiveMs(params, "saiDeleteDelayMs");
  if (saiDeleteDelayMs !== undefined) switches.saiDeleteDelayMs = saiDeleteDelayMs;
  if (params.get("saiDeleteFail") === "1") switches.saiDeleteFail = true;
  const saiNotice = params.get("saiNotice");
  if (saiNotice === "continues" || saiNotice === "done" || saiNotice === "failed") switches.saiNotice = saiNotice;
  if (params.get("saiStopFail") === "1") switches.saiStopFail = true;
  return switches;
}

export interface FirstCallSwitch {
  delayMs?: number;
  fail?: boolean;
  messageKey?: string;
}

const DEFAULT_MESSAGE_KEY = "ipc.failed";
const HOLD_STEP_MS = 50;

function wait(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

function networkFailure(messageKey: string) {
  return { code: "network_failed", messageKey, retry: "manual" as const };
}

interface SubscriptionInput {
  onEvent: (event: unknown) => void;
  onError?: (error: unknown) => void;
}

interface PendingSubscription {
  input: SubscriptionInput;
  buffer: unknown[];
  closed: boolean;
  unsubscribe?: () => void;
}

/**
 * Wraps the named method of one port so that its first call (or first
 * subscription delivery) waits `delayMs` and/or fails once. Calls made in the
 * same synchronous burst as the first one (React StrictMode's double effect)
 * share the fallback; every later call — the retry of the page — passes through.
 * Without a delay or failure the port is returned untouched.
 */
export function wrapFirstCall<P extends object, K extends keyof P>(
  port: P,
  method: K,
  options: FirstCallSwitch | undefined,
): P {
  const delayMs = options?.delayMs && options.delayMs > 0 ? options.delayMs : 0;
  const fail = options?.fail === true;
  if (!delayMs && !fail) return port;
  const original = port[method];
  if (typeof original !== "function") return port;
  const call = original as unknown as (...args: unknown[]) => unknown;
  const messageKey = options?.messageKey ?? DEFAULT_MESSAGE_KEY;

  let pending = true;
  const subscriptions = new Set<PendingSubscription>();
  let timer: ReturnType<typeof setTimeout> | undefined;

  const settle = () => {
    timer = undefined;
    const live = [...subscriptions].filter((entry) => !entry.closed);
    if (live.length === 0) return;
    pending = false;
    for (const entry of live) {
      if (fail) {
        entry.buffer = [];
        entry.input.onError?.(networkFailure(messageKey));
        continue;
      }
      const buffered = entry.buffer;
      entry.buffer = [];
      for (const event of buffered) entry.input.onEvent(event);
    }
  };

  const wrapped = (...args: unknown[]): unknown => {
    const input = args[0] as Partial<SubscriptionInput> | undefined;
    if (input && typeof input === "object" && typeof input.onEvent === "function") {
      if (!pending) return call.apply(port, args);
      const subscription: PendingSubscription = {
        input: input as SubscriptionInput,
        buffer: [],
        closed: false,
      };
      const proxy = {
        ...input,
        onEvent: (event: unknown) => {
          if (subscription.closed) return;
          if (pending) subscription.buffer.push(event);
          else subscription.input.onEvent(event);
        },
      };
      subscriptions.add(subscription);
      subscription.unsubscribe = call.apply(port, [proxy, ...args.slice(1)]) as () => void;
      if (pending && timer === undefined) timer = setTimeout(settle, delayMs);
      return () => {
        if (subscription.closed) return;
        subscription.closed = true;
        subscriptions.delete(subscription);
        subscription.unsubscribe?.();
        if (pending && subscriptions.size === 0 && timer !== undefined) {
          clearTimeout(timer);
          timer = undefined;
        }
      };
    }
    if (!pending) return call.apply(port, args);
    return (async () => {
      try {
        if (delayMs) await wait(delayMs);
        // Let a synchronous StrictMode burst share the first call before a
        // failure settles and closes the gate for the page's retry.
        else await Promise.resolve();
        if (fail) throw networkFailure(messageKey);
        return await call.apply(port, args);
      } finally {
        pending = false;
      }
    })();
  };
  (port as Record<PropertyKey, unknown>)[method] = wrapped;
  return port;
}

interface PagedInput { cursor?: string | null; limit: number }

/** Short works pages, so that the example library has a later page, and the first request for one fails. */
export function failFirstLaterPage<I extends PagedInput, R>(port: { worksPage(input: I): Promise<R> }, limit: number): void {
  const read = port.worksPage.bind(port);
  let failed = false;
  port.worksPage = async (input) => {
    if (input.cursor && !failed) {
      failed = true;
      throw networkFailure("drive.load_failed");
    }
    return read({ ...input, limit: Math.min(input.limit, limit) });
  };
}

declare global {
  /** Port methods that fail until a test takes them out again, e.g. `["entitiesPage"]`. */
  var previewFailing: readonly string[] | undefined;
  /** Port methods whose answers wait until a test takes them out again. */
  var previewHolding: readonly string[] | undefined;
}

/**
 * For failures in the middle of a session: a page also reads by itself (numbers of the chips,
 * previews of the cards, the reload after an import), so a failure that counts calls would be
 * used up by one of those. The test switches it on before its click and off before 重试.
 */
export function failOnDemand<P extends object, K extends keyof P & string>(port: P, method: K): void {
  const read = (port[method] as unknown as (input: unknown) => Promise<unknown>).bind(port);
  (port as Record<PropertyKey, unknown>)[method] = async (input: unknown) => {
    if (globalThis.previewFailing?.includes(method)) throw networkFailure("drive.load_failed");
    return read(input);
  };
}

/**
 * The same for a read that is still open: `libraryDelayMs` holds the first call only, and the reload after
 * an import has already asked for every entity list before a test can open 演员, 系列, 厂商 or 标签.
 */
export function holdOnDemand<P extends object, K extends keyof P & string>(port: P, method: K): void {
  const read = (port[method] as unknown as (input: unknown) => Promise<unknown>).bind(port);
  (port as Record<PropertyKey, unknown>)[method] = async (input: unknown) => {
    while (globalThis.previewHolding?.includes(method)) await wait(HOLD_STEP_MS);
    return read(input);
  };
}
