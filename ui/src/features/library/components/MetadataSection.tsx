import { useEffect, useRef, useState } from "react";
import type { LibraryEntityRef, LibraryFacetValue, LibraryPort, LibrarySubtitleStatus, LibraryWorkDetail } from "../../../domain/library";
import { foldLibraryName } from "../../../domain/library";
import { zhCN } from "../../../locales/zh-CN";
import { Icon } from "../../../components";
import { SubtitleBadge } from "./SubtitleBadge";
import { TagEditor } from "./TagEditor";
import { Thumb } from "../../../components/Thumb";

interface Props {
  detail: LibraryWorkDetail;
  subtitleCount: number;
  subtitleNames: readonly string[];
  /** SCRX R14: the background subtitle job state, for the failed+retry row. */
  subtitleStatus?: LibrarySubtitleStatus["state"];
  onRetrySubtitle?: () => void;
  thumbnailUrls: ReadonlyMap<string, string>;
  tagOptions: LibraryFacetValue[];
  port: Pick<LibraryPort, "tagsEdit">;
  sessionId: string;
  onOpenEntity: (kind: "actor" | "director" | "series" | "studio" | "label", entity: LibraryEntityRef) => void;
  onOpenTag: (tag: LibraryEntityRef) => void;
  onChanged?: () => void;
}

const text = zhCN.library.metadata;
const COPY_RESET_MS = 1500;

function formatRating(value: number): string {
  const tenths = Math.round(value * 10);
  return `${Math.trunc(tenths / 10)}.${Math.abs(tenths % 10)}`;
}

export function MetadataSection({ detail, subtitleCount, subtitleNames, subtitleStatus, onRetrySubtitle, thumbnailUrls, tagOptions, port, sessionId, onOpenEntity, onOpenTag, onChanged }: Props) {
  const [tags, setTags] = useState<LibraryEntityRef[]>(detail.tags);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const [copy, setCopy] = useState<"idle" | "done" | "failed">("idle");
  const copyTimer = useRef<number | null>(null);
  const sequence = useRef(0);

  useEffect(() => {
    setTags(detail.tags);
    setError("");
    setCopy("idle");
  }, [detail.folderId]);

  useEffect(() => () => {
    if (copyTimer.current !== null) window.clearTimeout(copyTimer.current);
  }, []);

  const code = detail.manualCode ?? detail.code;
  const copyCode = (value: string) => {
    if (copyTimer.current !== null) window.clearTimeout(copyTimer.current);
    // UX-01: the in-place confirmation lands in the click's own frame.
    setCopy("done");
    const settle = (state: "done" | "failed") => {
      setCopy(state);
      if (copyTimer.current !== null) window.clearTimeout(copyTimer.current);
      copyTimer.current = window.setTimeout(() => setCopy("idle"), COPY_RESET_MS);
    };
    if (!navigator.clipboard) {
      settle("failed");
      return;
    }
    void Promise.resolve()
      .then(() => navigator.clipboard.writeText(value))
      .then(() => settle("done"))
      .catch(() => settle("failed"));
  };
  const actor = (entity: LibraryEntityRef) => {
    const url = entity.avatarEntryId ? thumbnailUrls.get(entity.avatarEntryId) : undefined;
    return <button key={entity.entityId} type="button" className="mp-lib-person" onClick={() => onOpenEntity("actor", entity)}>
      <span className="mp-lib-avatar mp-lib-avatar--sm" aria-hidden="true">
        <Thumb src={url} kind="avatar" fallback={<span>{entity.name.charAt(0)}</span>} />
      </span>
      {entity.name}
    </button>;
  };

  const edit = async (add: string[], remove: number[], optimistic: () => void, rollback: () => void) => {
    const requestId = `tag-${Date.now()}-${++sequence.current}`;
    setBusy(true);
    setError("");
    optimistic();
    try {
      await port.tagsEdit({ expectedSessionId: sessionId, requestId, folderIds: [detail.folderId], add, remove });
      onChanged?.();
    } catch {
      rollback();
      setError(text.saveFailed);
    } finally {
      setBusy(false);
    }
  };

  const removeTag = (tag: LibraryEntityRef) => {
    const previous = tags;
    void edit([], [tag.entityId], () => setTags((list) => list.filter((item) => item.entityId !== tag.entityId)), () => setTags(previous));
  };

  const addTag = (name: string) => {
    const folded = foldLibraryName(name);
    if (tags.some((tag) => foldLibraryName(tag.name) === folded)) {
      return;
    }
    const existing = tagOptions.find((option) => foldLibraryName(option.name) === folded);
    const temp: LibraryEntityRef = existing
      ? { entityId: existing.entityId, name: existing.name, avatarEntryId: existing.avatarEntryId }
      : { entityId: -Date.now(), name: name.trim(), avatarEntryId: null };
    const previous = tags;
    void edit([name], [], () => setTags((list) => [...list, temp]), () => setTags(previous));
  };

  const hasFacts = Boolean(code || detail.releaseDate || detail.runtimeMin || detail.rating || detail.series || detail.studio || detail.label || detail.actors.length || detail.directors.length || tags.length || subtitleCount > 0 || subtitleStatus === "failed");
  if (!hasFacts) {
    return <p className="mp-lib-meta-unscraped" role="status">{text.unscraped}</p>;
  }

  return <>
    <dl className="mp-lib-meta" aria-label={text.aria}>
      {code && <>
        <dt>{text.facts.code}</dt>
        <dd><span className="mp-lib-meta-code">
          <span className="mp-lib-meta-plain">{code}</span>
          <button type="button" className="mp-lib-copy" aria-label={text.copyCode} title={text.copyCode} onClick={() => copyCode(code)}>
            <Icon name="copy" size={14} />
          </button>
          {copy !== "idle" && <span className={`mp-lib-copy-state${copy === "failed" ? " is-failed" : ""}`} role="status">
            {copy === "failed" ? text.copyFailed : text.copied}
          </span>}
        </span></dd>
      </>}
      {detail.releaseDate && <><dt>{text.facts.release}</dt><dd><span className="mp-lib-meta-plain">{detail.releaseDate}</span></dd></>}
      {detail.runtimeMin !== null && <><dt>{text.facts.runtime}</dt><dd><span className="mp-lib-meta-plain">{text.minutes(detail.runtimeMin)}</span></dd></>}
      {detail.rating !== null && <><dt>{text.facts.rating}</dt><dd><span className="mp-lib-meta-plain">{formatRating(detail.rating)}</span></dd></>}
      {detail.directors.length > 0 && <><dt>{text.facts.director}</dt><dd className="mp-lib-people">
        {detail.directors.map((director) => <button key={director.entityId} type="button" className="mp-lib-meta-link" onClick={() => onOpenEntity("director", director)}>{director.name}</button>)}
      </dd></>}
      {detail.studio && <><dt>{text.facts.studio}</dt><dd><button type="button" className="mp-lib-meta-link" onClick={() => onOpenEntity("studio", detail.studio!)}>{detail.studio.name}</button></dd></>}
      {detail.label && <><dt>{text.facts.label}</dt><dd><button type="button" className="mp-lib-meta-link" onClick={() => onOpenEntity("label", detail.label!)}>{detail.label.name}</button></dd></>}
      {detail.series && <><dt>{text.facts.series}</dt><dd><button type="button" className="mp-lib-meta-link" onClick={() => onOpenEntity("series", detail.series!)}>{detail.series.name}</button></dd></>}
      {detail.actors.length > 0 && <><dt>{text.facts.actors}</dt><dd className="mp-lib-people">{detail.actors.map(actor)}</dd></>}
      {subtitleCount > 0 && <>
        <dt>{text.facts.subtitle}</dt>
        <dd className="mp-lib-subtitle">
          <SubtitleBadge />
          <span>{text.subtitleCopies(subtitleCount)}</span>
          {subtitleNames.length > 0 && <span className="mp-lib-subtitle-files">
            {subtitleNames.map((name) => <span key={name} className="mp-text-truncate" title={name}>{name}</span>)}
          </span>}
        </dd>
      </>}
      {subtitleStatus === "failed" && <>
        <dt>{text.facts.subtitle}</dt>
        <dd className="mp-lib-subtitle">
          <span className="mp-lib-meta-error" role="status">{text.subtitleFailed}</span>
          {onRetrySubtitle && <button type="button" className="mp-lib-meta-link" onClick={onRetrySubtitle}>{zhCN.library.scrape.retry}</button>}
        </dd>
      </>}
      <dt className="mp-lib-tag-label">{text.label}</dt>
      <dd className="mp-lib-tag-dd">
        <TagEditor tags={tags} suggestions={tagOptions} onAdd={addTag} onRemove={removeTag}
          onOpenTag={onOpenTag} busy={busy} />
      </dd>
    </dl>
    {error && <p className="mp-lib-meta-error" role="alert">{error}</p>}
  </>;
}
