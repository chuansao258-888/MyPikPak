import { useEffect, useMemo, useRef, useState, type KeyboardEvent } from "react";
import { ActionButton, Button, Dialog, Icon } from "../../../components";
import { Thumb } from "../../../components/Thumb";
import { Truncate } from "../../../components/Truncate";
import { formatDetailTime } from "../../../domain/format";
import type { LibraryPort, ScrapeCandidate } from "../../../domain/library";
import { zhCN } from "../../../locales/zh-CN";

const text = zhCN.library.scrape;
const EMPTY_PICTURES: ReadonlyMap<string, string> = new Map();

export type CandidateDialogPort = Pick<LibraryPort, "candidatePictures" | "workLength">;

// reuse-ignore: joins the facts of a found work; the date comes from formatDetailTime.
export function candidateFacts(candidate: ScrapeCandidate): string {
  const timestamp = Date.parse(candidate.releaseDate);
  const date = candidate.releaseDate && Number.isFinite(timestamp)
    ? formatDetailTime(timestamp, { dateOnly: true, utc: true }) : candidate.releaseDate;
  return [candidate.maker, date, candidate.runtimeMin === null ? "" : zhCN.library.metadata.minutes(candidate.runtimeMin),
    candidate.performers.filter(Boolean).join("、")].filter(Boolean).join(" · ");
}

function nearestCandidate(candidates: readonly ScrapeCandidate[], minutes: number | null): string | null {
  if (minutes === null || !Number.isFinite(minutes)) return null;
  let nearest: string | null = null;
  let closest = Number.POSITIVE_INFINITY;
  let tied = false;
  for (const candidate of candidates) {
    if (candidate.runtimeMin === null) continue;
    const gap = Math.abs(candidate.runtimeMin - minutes);
    if (gap < closest) {
      nearest = candidate.candidateId;
      closest = gap;
      tied = false;
    } else if (gap === closest) {
      tied = true;
    }
  }
  return nearest !== null && !tied && closest <= 5 ? nearest : null;
}

export interface CandidateDialogProps {
  open: boolean;
  sessionId: string;
  jobId: string | null;
  folderId: string;
  code: string;
  candidates: readonly ScrapeCandidate[];
  port?: CandidateDialogPort;
  originElement?: HTMLElement | null;
  onClose: () => void;
  onChoose: (candidate: ScrapeCandidate) => void;
  onLeaveOut?: () => void;
}

// reuse-ignore: the choice of a work, drawn with Dialog.
export function CandidateDialog({
  open,
  sessionId,
  jobId,
  folderId,
  code,
  candidates,
  port,
  originElement,
  onClose,
  onChoose,
  onLeaveOut,
}: CandidateDialogProps) {
  const identity = `${sessionId}\u0000${jobId ?? ""}\u0000${folderId}`;
  const identityRef = useRef(identity);
  identityRef.current = identity;
  const openRef = useRef(open);
  openRef.current = open;
  const choiceRefs = useRef(new Map<string, HTMLButtonElement>());
  const [pictures, setPictures] = useState<{ identity: string; urls: ReadonlyMap<string, string> }>({
    identity: "",
    urls: EMPTY_PICTURES,
  });
  const [length, setLength] = useState<{ identity: string; minutes: number | null }>({
    identity: "",
    minutes: null,
  });
  const [manualChoice, setManualChoice] = useState<{ identity: string; candidateId?: string }>({
    identity: "",
  });

  useEffect(() => {
    if (!open) return;
    let active = true;
    const current = identity;
    setPictures((state) => state.identity === current ? state : { identity: current, urls: EMPTY_PICTURES });
    setLength((state) => state.identity === current ? state : { identity: current, minutes: null });
    setManualChoice((state) => state.identity === current ? state : { identity: current });

    if (sessionId && jobId && typeof port?.candidatePictures === "function") {
      void port.candidatePictures({ expectedSessionId: sessionId, jobId, folderId }).then((answer) => {
        if (!active || !openRef.current || identityRef.current !== current) return;
        const urls = new Map<string, string>();
        for (const picture of answer.pictures) {
          if (picture.url) urls.set(picture.candidateId, picture.url);
        }
        setPictures({ identity: current, urls });
      }).catch(() => undefined);
    }

    if (sessionId && typeof port?.workLength === "function") {
      void port.workLength({ expectedSessionId: sessionId, folderId }).then((answer) => {
        if (!active || !openRef.current || identityRef.current !== current) return;
        setLength({
          identity: current,
          minutes: typeof answer.minutes === "number" && Number.isFinite(answer.minutes) ? answer.minutes : null,
        });
      }).catch(() => undefined);
    }
    return () => { active = false; };
  }, [folderId, identity, jobId, open, port, sessionId]);

  const urls = pictures.identity === identity ? pictures.urls : EMPTY_PICTURES;
  const minutes = length.identity === identity ? length.minutes : null;
  const nearest = useMemo(() => nearestCandidate(candidates, minutes), [candidates, minutes]);
  const manual = manualChoice.identity === identity ? manualChoice.candidateId : undefined;
  const selectedId = manual !== undefined ? manual : nearest;
  const selected = selectedId === null ? null : candidates.find((candidate) => candidate.candidateId === selectedId) ?? null;

  // The focus stands on 「用这部」 or the panel when the dialog opens; the arrows choose from there too.
  const moveChoice = (event: KeyboardEvent) => {
    if (event.altKey || event.ctrlKey || event.metaKey || !candidates.length) return;
    const last = candidates.length - 1;
    const current = candidates.findIndex((candidate) => candidate.candidateId === selectedId);
    const forward = current === last ? 0 : current + 1;
    const back = current <= 0 ? last : current - 1;
    const next = new Map([["ArrowDown", forward], ["ArrowRight", forward], ["ArrowUp", back], ["ArrowLeft", back], ["Home", 0], ["End", last]]).get(event.key);
    const candidate = next === undefined ? undefined : candidates[next];
    if (!candidate) return;
    event.preventDefault();
    setManualChoice({ identity, candidateId: candidate.candidateId });
    choiceRefs.current.get(candidate.candidateId)?.focus();
  };

  const close = () => {
    const restore = originElement;
    restore?.focus({ preventScroll: true });
    onClose();
    if (restore) queueMicrotask(() => {
      if (restore.isConnected) restore.focus({ preventScroll: true });
    });
  };

  return <Dialog
    open={open}
    labelledBy="candidate-dialog-title"
    className="mp-candidate-dialog"
    originElement={originElement}
    onOtherKey={moveChoice}
    onClose={close}
  >
    <header className="mp-dialog-header">
      <h2 id="candidate-dialog-title"><Truncate text={text.candidateTitle(code, candidates.length)} /></h2>
    </header>
    <div className="mp-dialog-body mp-candidate-dialog-body">
      {minutes === null
        ? <p className="mp-candidate-mine" aria-hidden="true" />
        : <Truncate as="p" className="mp-candidate-mine" text={text.workLength(minutes)} />}
      <div className="mp-candidate-cards" role="radiogroup" aria-label={text.candidateList}>
        {candidates.map((candidate, index) => {
          const title = candidate.title || candidate.candidateId;
          const facts = candidateFacts(candidate);
          const checked = selectedId === candidate.candidateId;
          return <ActionButton
            key={candidate.candidateId}
            ref={(node) => {
              if (node) choiceRefs.current.set(candidate.candidateId, node);
              else choiceRefs.current.delete(candidate.candidateId);
            }}
            intent="row"
            role="radio"
            aria-checked={checked}
            tabIndex={selectedId === null ? (index === 0 ? 0 : -1) : (checked ? 0 : -1)}
            className="mp-candidate-card"
            onClick={() => setManualChoice({ identity, candidateId: candidate.candidateId })}
          >
            <Thumb
              kind="cover"
              src={urls.get(candidate.candidateId) ?? null}
              alt=""
              ariaHidden
              fade={false}
              className="mp-candidate-cover"
              placeholder={<span className="mp-candidate-cover-placeholder"><Icon name="image" size={24} /></span>}
              fallback={<span className="mp-candidate-cover-placeholder"><Icon name="image" size={24} /></span>}
            />
            <span className="mp-candidate-copy">
              <Truncate lines={2} className="mp-candidate-title" text={title} />
              {facts ? <Truncate lines={2} className="mp-candidate-facts" text={facts} /> : null}
              {nearest === candidate.candidateId ? (
                <span className="mp-candidate-near">
                  <Icon name="check" size={12} />
                  <Truncate text={text.nearestLength} />
                </span>
              ) : null}
            </span>
          </ActionButton>;
        })}
      </div>
    </div>
    <footer className="mp-dialog-footer">
      <Button onClick={() => { onLeaveOut?.(); close(); }}>{text.leaveOutNone}</Button>
      <span className="mp-candidate-footer-actions">
        <Button data-dialog-cancel>{zhCN.library.scrape.cancel}</Button>
        <Button variant="primary" data-dialog-confirm disabled={!selected} onClick={() => { if (selected) onChoose(selected); }}>
          {text.useCandidate}
        </Button>
      </span>
    </footer>
  </Dialog>;
}
