import { useEffect, useRef, useState, type ReactNode } from "react";
import type { LibraryEntityRef, LibraryFacetValue, LibraryPort, LibrarySubtitleStatus, LibraryWorkDetail } from "../../../domain/library";
import { foldLibraryName } from "../../../domain/library";
import { formatRating } from "../../../domain/format";
import { zhCN } from "../../../locales/zh-CN";
import { ActionButton, Icon } from "../../../components";
import { SubtitleBadge } from "./SubtitleBadge";
import { TagEditor } from "./TagEditor";
import { Thumb } from "../../../components/Thumb";
import { InlineNotice } from "../../../components/InlineNotice";
import { SpaceNotice } from "../../../components/SpaceNotice";
import { driveSpaceCode } from "../../../domain/driveSpace";
import { actorPhotoSource, type ActorPhotoUrls } from "../domain/actorPhoto";

const NO_PHOTO_URLS: ActorPhotoUrls = new Map();

interface Props {
  detail: LibraryWorkDetail;
  subtitleCount: number;
  subtitleNames: readonly string[];
  /** SCRX R14: the background subtitle job state, for the failed+retry row. */
  subtitleStatus?: LibrarySubtitleStatus["state"];
  /** SPC-B02/B04: the quota refusal that ended the subtitle job. */
  subtitleErrorCode?: string | null;
  onRetrySubtitle?: () => void;
  thumbnailUrls: ReadonlyMap<string, string>;
  /** APH: local actor photo addresses for the cast. */
  photoUrls?: ActorPhotoUrls;
  onPhotoError?: (url: string) => void;
  tagOptions: LibraryFacetValue[];
  port: Pick<LibraryPort, "tagsEdit">;
  sessionId: string;
  onOpenEntity: (kind: "actor" | "director" | "series" | "studio" | "label", entity: LibraryEntityRef) => void;
  onOpenTag: (tag: LibraryEntityRef) => void;
  /** A tag edit is finished; these are the tags of the work now. */
  onChanged?: (tags: LibraryEntityRef[]) => void;
  /** UI-20: the heading shown on the work page; the code row is left out when it equals it. */
  displayTitle?: string | null;
  /** UI-23: the inline 番号 editor rendered in the 番号 row itself. */
  manualCodeEditor?: ReactNode;
}

const text = zhCN.library.metadata;
const COPY_RESET_MS = 1500;

export function MetadataSection({ detail, subtitleCount, subtitleNames, subtitleStatus, subtitleErrorCode, onRetrySubtitle, thumbnailUrls, photoUrls = NO_PHOTO_URLS, onPhotoError, tagOptions, port, sessionId, onOpenEntity, onOpenTag, onChanged, displayTitle, manualCodeEditor }: Props) {
  const [tags, setTags] = useState<LibraryEntityRef[]>(detail.tags);
  const subtitleSpace = driveSpaceCode(subtitleErrorCode);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const [copy, setCopy] = useState<"idle" | "done" | "failed">("idle");
  const copyTimer = useRef<number | null>(null);
  const sequence = useRef(0);
  const subtitleState = subtitleStatus === "pending" ? text.subtitlePending
    : subtitleStatus === "running" ? text.subtitleRunning
      : subtitleStatus === "none" ? text.subtitleNone
        : subtitleStatus === "done" && subtitleCount === 0 ? text.subtitleDone
          : null;

  useEffect(() => {
    setTags(detail.tags);
    setError("");
    setCopy("idle");
  }, [detail.folderId]);
  // Q13: tags that were read again replace the shown ones, but never an edit that is still being saved.
  const saving = useRef(busy);
  saving.current = busy;
  useEffect(() => { if (!saving.current) setTags(detail.tags); }, [detail.tags]);
  // G4: a refused edit goes back to these, not to those at the click: a scrape may have brought new ones since.
  const lastRead = useRef(detail.tags);
  lastRead.current = detail.tags;

  useEffect(() => () => {
    if (copyTimer.current !== null) window.clearTimeout(copyTimer.current);
  }, []);

  const code = detail.manualCode ?? detail.code;
  const showCode = Boolean(code) && code !== displayTitle;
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
    const source = actorPhotoSource(entity, photoUrls, thumbnailUrls);
    const url = source.kind === "letter" ? undefined : source.url;
    const initial = entity.name.charAt(0);
    return <ActionButton intent="link" key={entity.entityId} className="mp-lib-person" onClick={() => onOpenEntity("actor", entity)}>
      <span className="mp-lib-avatar mp-lib-avatar--sm" aria-hidden="true" data-photo-source={source.kind}>
        <Thumb src={url} kind="avatar" placeholder={<span>{initial}</span>} fallback={<span>{initial}</span>} onError={onPhotoError} />
      </span>
      {entity.name}
    </ActionButton>;
  };

  const edit = async (add: string[], remove: number[], next: LibraryEntityRef[]) => {
    const requestId = `tag-${Date.now()}-${++sequence.current}`;
    setBusy(true);
    setError("");
    setTags(next);
    try {
      await port.tagsEdit({ expectedSessionId: sessionId, requestId, folderIds: [detail.folderId], add, remove });
      onChanged?.(next);
    } catch {
      setTags(lastRead.current);
      setError(text.saveFailed);
    } finally {
      setBusy(false);
    }
  };

  const removeTag = (tag: LibraryEntityRef) => {
    void edit([], [tag.entityId], tags.filter((item) => item.entityId !== tag.entityId));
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
    void edit([name], [], [...tags, temp]);
  };

  const showCodeRow = showCode || Boolean(manualCodeEditor);
  const hasFacts = Boolean(showCodeRow || detail.releaseDate || detail.runtimeMin || detail.rating || detail.series || detail.studio || detail.label || detail.actors.length || detail.directors.length || tags.length || subtitleCount > 0 || subtitleState || subtitleStatus === "failed");
  if (!hasFacts) {
    return <p className="mp-lib-meta-unscraped" role="status">{text.unscraped}</p>;
  }

  return <>
    <dl className="mp-lib-meta" aria-label={text.aria}>
      {showCodeRow && <>
        <dt>{text.facts.code}</dt>
        <dd>{manualCodeEditor ?? <span className="mp-lib-meta-code">
          <span className="mp-lib-meta-plain">{code}</span>
          <ActionButton intent="link" className="mp-lib-copy" aria-label={text.copyCode} title={text.copyCode} onClick={() => copyCode(code ?? "")}>
            <Icon name="copy" size={14} />
          </ActionButton>
          {copy !== "idle" && <span className={`mp-lib-copy-state${copy === "failed" ? " is-failed" : ""}`} role="status">
            {copy === "failed" ? text.copyFailed : text.copied}
          </span>}
        </span>}</dd>
      </>}
      {detail.releaseDate && <><dt>{text.facts.release}</dt><dd><span className="mp-lib-meta-plain">{detail.releaseDate}</span></dd></>}
      {detail.runtimeMin !== null && <><dt>{text.facts.runtime}</dt><dd><span className="mp-lib-meta-plain">{text.minutes(detail.runtimeMin)}</span></dd></>}
      {detail.rating !== null && <><dt>{text.facts.rating}</dt><dd><span className="mp-lib-meta-plain">{formatRating(detail.rating)}</span></dd></>}
      {detail.directors.length > 0 && <><dt>{text.facts.director}</dt><dd className="mp-lib-people">
        {detail.directors.map((director) => <ActionButton intent="link" key={director.entityId} className="mp-lib-meta-link" onClick={() => onOpenEntity("director", director)}>{director.name}</ActionButton>)}
      </dd></>}
      {detail.studio && <><dt>{text.facts.studio}</dt><dd><ActionButton intent="link" className="mp-lib-meta-link" onClick={() => onOpenEntity("studio", detail.studio!)}>{detail.studio.name}</ActionButton></dd></>}
      {detail.label && <><dt>{text.facts.label}</dt><dd><ActionButton intent="link" className="mp-lib-meta-link" onClick={() => onOpenEntity("label", detail.label!)}>{detail.label.name}</ActionButton></dd></>}
      {detail.series && <><dt>{text.facts.series}</dt><dd><ActionButton intent="link" className="mp-lib-meta-link" onClick={() => onOpenEntity("series", detail.series!)}>{detail.series.name}</ActionButton></dd></>}
      {detail.actors.length > 0 && <><dt>{text.facts.actors}</dt><dd className="mp-lib-people">{detail.actors.map(actor)}</dd></>}
      {subtitleCount > 0 && <>
        <dt>{text.facts.subtitle}</dt>
        <dd className="mp-lib-subtitle">
          <SubtitleBadge />
          <span>{text.subtitleCopies(subtitleCount)}</span>
          {subtitleNames.length > 0 && <span className="mp-lib-subtitle-files">
            {subtitleNames.map((name) => <span key={name} className="mp-text-truncate" title={name}>{name}</span>)}
          </span>}
          {subtitleState && <span role="status">{subtitleState}</span>}
        </dd>
      </>}
      {subtitleCount === 0 && subtitleState && <>
        <dt>{text.facts.subtitle}</dt>
        <dd className="mp-lib-subtitle"><span role="status">{subtitleState}</span></dd>
      </>}
      {subtitleStatus === "failed" && <>
        <dt>{text.facts.subtitle}</dt>
        <dd className="mp-lib-subtitle mp-lib-subtitle--failed">
          {subtitleSpace
            ? <SpaceNotice code={subtitleSpace} labels={zhCN.driveSpace} size="sm"
              undone={zhCN.driveSpace.undone.subtitle} />
            : <span className="mp-lib-meta-error" role="status">{text.subtitleFailed}</span>}
          {onRetrySubtitle && <ActionButton intent="link" className="mp-lib-meta-link" onClick={onRetrySubtitle}>{zhCN.library.scrape.retry}</ActionButton>}
        </dd>
      </>}
      <dt className="mp-lib-tag-label">{text.label}</dt>
      <dd className="mp-lib-tag-dd">
        <TagEditor tags={tags} suggestions={tagOptions} onAdd={addTag} onRemove={removeTag}
          onOpenTag={onOpenTag} busy={busy} />
      </dd>
    </dl>
    {error && <InlineNotice className="mp-lib-meta-error" tone="error" message={error} />}
  </>;
}
