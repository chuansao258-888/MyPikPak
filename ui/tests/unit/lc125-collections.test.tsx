import { useState } from "react";
import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { ActiveSessionProvider, FeedbackProvider, FeedbackRegion } from "../../src/components/feedback";
import { CollectionPickerHost } from "../../src/app/CollectionPickerHost";
import { CollectionDialogs } from "../../src/features/collections/components/CollectionDialogs";
import type { CollectionNode, CollectionsPort } from "../../src/domain/collections";
import { zhCN } from "../../src/locales/zh-CN";
import { expectStepsAside } from "./helpers/stepsAside";

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

const nodes: CollectionNode[] = [
  { collectionId: "c1", parentId: null, name: "收藏夹一", itemCount: 0, directItemCount: 0, createdAtMs: 0, updatedAtMs: 0 },
  { collectionId: "c2", parentId: null, name: "收藏夹二", itemCount: 0, directItemCount: 0, createdAtMs: 0, updatedAtMs: 0 },
];

function makePort(setMemberships: CollectionsPort["setMemberships"]): CollectionsPort {
  return {
    listTree: vi.fn().mockResolvedValue(nodes),
    entryMemberships: vi.fn().mockResolvedValue([{ entryId: "e1", collectionIds: [] }]),
    setMemberships,
    create: vi.fn(),
  } as unknown as CollectionsPort;
}

function HostHarness({
  port,
  onPublishFeedback,
  publishWhenFree,
}: {
  port: CollectionsPort;
  onPublishFeedback?: (message: string) => void;
  publishWhenFree?: (message: string) => void;
}) {
  const [req, setReq] = useState<{ entryIds: string[]; restore?: { changes: Record<string, boolean>; error: string } } | null>({ entryIds: ["e1"] });
  return (
    <FeedbackProvider>
      <FeedbackRegion id="app" />
      {req ? (
        <CollectionPickerHost
          port={port}
          sessionId="s1"
          accountKey="a1"
          entryIds={req.entryIds}
          restore={req.restore}
          onClose={() => setReq(null)}
          onReopen={(ids, restore) => setReq({ entryIds: ids, restore })}
          onPublishFeedback={onPublishFeedback}
          publishWhenFree={publishWhenFree}
        />
      ) : null}
    </FeedbackProvider>
  );
}

describe("LC-125 R3 collection picker steps aside", () => {
  it("lc125_collection_picker_steps_aside", async () => {
    const def = deferred<void>();
    const setMemberships = vi.fn().mockReturnValue(def.promise);
    const port = makePort(setMemberships);

    render(<HostHarness port={port} />);

    await screen.findByText("收藏夹一");
    fireEvent.click(screen.getByRole("checkbox", { name: "收藏夹一" }));
    const confirmBtn = screen.getByRole("button", { name: zhCN.collections.done });

    await expectStepsAside({
      confirm: () => {
        fireEvent.click(confirmBtn);
        fireEvent.click(confirmBtn);
      },
      expectSteppedAside: () => {
        expect(setMemberships).toHaveBeenCalledTimes(1);
        expect(setMemberships).toHaveBeenCalledWith(expect.objectContaining({
          entryIds: ["e1"],
          addCollectionIds: ["c1"],
          removeCollectionIds: [],
        }));
      },
      fail: () => {
        def.reject({ code: "rate_limited", messageKey: "ipc.rate_limited" });
      },
      expectAfterFailure: () => {
        expect(screen.getByText("没有加入「收藏夹一」：操作过于频繁，请稍后再试。")).toBeTruthy();
        expect(screen.getByText(zhCN.shell.app.view)).toBeTruthy();
      },
    });

    fireEvent.click(screen.getByText(zhCN.shell.app.view));
    await screen.findByText("收藏夹一");
    await waitFor(() => expect(screen.getByRole("checkbox", { name: "收藏夹一" })).toBeChecked());
    expect(screen.getByText("操作过于频繁，请稍后再试。")).toBeVisible();
  });

  it("lc125_ft4_collection_picker_unmounted_after_session_change_publishes_no_notice", async () => {
    const def = deferred<void>();
    const setMemberships = vi.fn().mockReturnValue(def.promise);
    const port = makePort(setMemberships);
    const activeSessionIdRef = { current: "s1" as string | null };

    const { rerender } = render(
      <FeedbackProvider>
        <ActiveSessionProvider sessionIdRef={activeSessionIdRef}>
          <FeedbackRegion id="app" />
          <CollectionPickerHost
            port={port}
            sessionId="s1"
            accountKey="a1"
            entryIds={["e1"]}
            onClose={vi.fn()}
            onReopen={vi.fn()}
          />
        </ActiveSessionProvider>
      </FeedbackProvider>,
    );

    await screen.findByText("收藏夹一");
    fireEvent.click(screen.getByRole("checkbox", { name: "收藏夹一" }));
    fireEvent.click(screen.getByRole("button", { name: zhCN.collections.done }));
    await waitFor(() => expect(setMemberships).toHaveBeenCalledTimes(1));

    // Unmount owner and switch session before the late answer arrives.
    rerender(
      <FeedbackProvider>
        <ActiveSessionProvider sessionIdRef={activeSessionIdRef}>
          <FeedbackRegion id="app" />
        </ActiveSessionProvider>
      </FeedbackProvider>,
    );
    activeSessionIdRef.current = "s2";

    await act(async () => {
      def.reject({ code: "rate_limited", messageKey: "ipc.rate_limited" });
    });

    expect(screen.queryByText(zhCN.shell.app.view)).toBeNull();
    expect(screen.queryByText(/没有加入/)).toBeNull();
  });

  it("lc125_ft9_collection_dialogs_owner_steps_aside", async () => {
    const def = deferred<void>();
    const setMemberships = vi.fn().mockReturnValue(def.promise);
    const port = makePort(setMemberships);

    function DialogsHarness() {
      const [picker, setPicker] = useState<string[] | null>(["e1"]);
      return (
        <FeedbackProvider>
          <FeedbackRegion id="app" />
          <CollectionDialogs
            port={port}
            sessionId="s1"
            accountKey="a1"
            onPublishFeedback={vi.fn()}
            flashEntries={vi.fn()}
            context={null}
            setContext={vi.fn()}
            chosen={[]}
            onOpen={vi.fn()}
            actionGroups={[]}
            collectionContext={null}
            setCollectionContext={vi.fn()}
            openCollectionCard={vi.fn()}
            picker={picker}
            setPicker={setPicker}
            importOpen={false}
            setImportOpen={vi.fn()}
            deletePrompt={null}
            setDeletePrompt={vi.fn()}
            confirmDelete={vi.fn()}
            confirm={false}
            selectedCount={0}
            setConfirm={vi.fn()}
            trash={vi.fn()}
          />
        </FeedbackProvider>
      );
    }

    render(<DialogsHarness />);
    await screen.findByText("收藏夹一");
    fireEvent.click(screen.getByRole("checkbox", { name: "收藏夹一" }));
    const confirmBtn = screen.getByRole("button", { name: zhCN.collections.done });

    await expectStepsAside({
      confirm: () => fireEvent.click(confirmBtn),
      expectSteppedAside: () => {
        expect(setMemberships).toHaveBeenCalledTimes(1);
      },
      fail: () => def.reject({ code: "rate_limited", messageKey: "ipc.rate_limited" }),
      expectAfterFailure: () => {
        expect(screen.getByText("没有加入「收藏夹一」：操作过于频繁，请稍后再试。")).toBeVisible();
        expect(screen.getByText(zhCN.shell.app.view)).toBeVisible();
      },
    });
  });

  it("lc125_collection_picker_short_notice_one_and_many", async () => {
    const publish = vi.fn();
    const setMemberships = vi.fn().mockResolvedValue(undefined);
    const port = makePort(setMemberships);

    const view = render(<HostHarness port={port} onPublishFeedback={publish} />);
    await screen.findByText("收藏夹一");
    fireEvent.click(screen.getByRole("checkbox", { name: "收藏夹一" }));
    fireEvent.click(screen.getByRole("button", { name: zhCN.collections.done }));
    await waitFor(() => expect(publish).toHaveBeenCalledWith(zhCN.collections.addedOne("收藏夹一"), "check", undefined));
    view.unmount();

    const publishMany = vi.fn();
    render(<HostHarness port={port} onPublishFeedback={publishMany} />);
    await screen.findByText("收藏夹一");
    fireEvent.click(screen.getByRole("checkbox", { name: "收藏夹一" }));
    fireEvent.click(screen.getByRole("checkbox", { name: "收藏夹二" }));
    await act(async () => {
      fireEvent.click(screen.getByRole("button", { name: zhCN.collections.done }));
    });
    await waitFor(() => expect(publishMany).toHaveBeenCalledWith(zhCN.collections.updatedNotice, "check", undefined));
  });

  it("lc125_collection_picker_success_waits_for_a_notice_with_undo", async () => {
    const publish = vi.fn();
    const whenFree = vi.fn();
    render(<HostHarness port={makePort(vi.fn().mockResolvedValue(undefined))} onPublishFeedback={publish} publishWhenFree={whenFree} />);
    await screen.findByText("收藏夹一");
    fireEvent.click(screen.getByRole("checkbox", { name: "收藏夹一" }));
    fireEvent.click(screen.getByRole("button", { name: zhCN.collections.done }));
    await waitFor(() => expect(whenFree).toHaveBeenCalledWith(zhCN.collections.addedOne("收藏夹一"), "check", undefined));
    expect(publish).not.toHaveBeenCalled();
  });
});
