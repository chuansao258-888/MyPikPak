import { useLayoutEffect, useRef } from "react";
import { Button } from "../../../components";
import { zhCN } from "../../../locales/zh-CN";
import type { ActorPhotoRun } from "../hooks/useActorPhotoRun";

/** APH: 获取头像, its progress with 停止, and the end text, all in one place behind the search field. */
// reuse-ignore: button, progress and end text of one background run; CollectionRecentSubmenu is a menu of lists
export function ActorPhotoSlot({ run, missing }: { run: ActorPhotoRun; missing: number }) {
  const text = zhCN.library.actorPhotos;
  const { notice } = run;
  const state = run.running ? "running" : notice ? "notice" : missing > 0 && !run.stopping ? "idle" : null;
  const progressText = text.running(run.done, run.total);
  const noticeText = !notice ? ""
    : notice.kind === "found" ? text.found(notice.found, notice.remaining)
      : notice.kind === "closed" ? text.javdbClosed(notice.remaining)
        : text.failed;

  // V8: the two buttons replace each other, some time apart after 停止. A pressed button takes the focus with it
  // when it goes; the next one gets it, unless the user has put the focus somewhere else by then.
  const slotRef = useRef<HTMLDivElement>(null);
  const hadFocus = useRef(false);
  useLayoutEffect(() => {
    if (!hadFocus.current) return;
    if (document.activeElement !== document.body) { hadFocus.current = false; return; }
    slotRef.current?.querySelector("button")?.focus({ preventScroll: true });
  }, [state]);

  if (!state) return null;
  return <div ref={slotRef} className="mp-lib-photo-slot" data-state={state}
    onFocus={() => { hadFocus.current = true; }} onBlur={() => { hadFocus.current = false; }}
    // F6: a button clicks on every repeat of a held Enter, and the next button already has the focus then.
    onKeyDown={(event) => { if (event.repeat && event.key === "Enter") event.preventDefault(); }}>
    {state === "running" && <>
      <span className="mp-lib-photo-text mp-text-truncate" role="status" title={progressText}>{progressText}</span>
      <Button variant="secondary" size="sm" onClick={run.stop}>{text.stop}</Button>
    </>}
    {state === "notice" && <span className="mp-lib-photo-text mp-text-truncate" role="status" title={noticeText}>{noticeText}</span>}
    {state === "idle" && <Button variant="secondary" size="sm" className="mp-lib-photo-start" onClick={run.start}>{text.fetch}</Button>}
  </div>;
}
