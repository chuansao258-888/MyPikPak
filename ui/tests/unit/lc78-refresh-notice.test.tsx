import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi, type Mock } from "vitest";
import { FeedbackProvider, FeedbackRegion, useFeedback } from "../../src/components";
import { FilesPage, type DriveEntry, type DrivePort } from "../../src/features/files";
import { zhCN } from "../../src/locales/zh-CN";

const NOTICE = "刷新失败，显示的是上次的内容";

const kept: DriveEntry = {
  id: "kept",
  name: "保留的文件",
  kind: "file",
  category: "doc",
  sizeBytes: 1,
  modifiedAt: null,
  starred: false,
};

const folder: DriveEntry = {
  id: "folder",
  name: "子目录",
  kind: "folder",
  category: "folder",
  sizeBytes: null,
  modifiedAt: null,
  starred: false,
};

type ForceSync = NonNullable<DrivePort["forceSync"]>;
type PublishFeedback = (
  message: string,
  icon?: "check" | "alert",
  action?: { label: string; onClick: () => void },
) => void;

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (error: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

function error(code: string) {
  return { code, messageKey: "drive.load_failed", retry: "manual" as const };
}

function listing(parentId: string | null) {
  return parentId === folder.id
    ? { items: [{ ...kept, id: "child", name: "子目录中的文件" }], nextCursor: null }
    : { items: [kept, folder], nextCursor: null };
}

function FilesHarness({
  drivePort,
  sessionId = "session",
  active = true,
  onPublishFeedback,
}: {
  drivePort: DrivePort;
  sessionId?: string;
  active?: boolean;
  onPublishFeedback: Mock<PublishFeedback>;
}) {
  const { publish } = useFeedback();
  return (
    <>
      <FilesPage
        active={active}
        sessionId={sessionId}
        drivePort={drivePort}
        rootResetSignal={0}
        onSessionChanged={vi.fn()}
        onPublishFeedback={(message, icon, action) => {
          onPublishFeedback(message, icon, action);
          if (icon === "alert") {
            publish({ kind: "error", tone: "error", message, region: "app", replaceKey: "app-error" });
          } else {
            publish({ kind: "success", tone: "success", message, action });
          }
        }}
      />
      <FeedbackRegion id="app" />
    </>
  );
}

function tree(props: Parameters<typeof FilesHarness>[0]) {
  return (
    <FeedbackProvider dismissLabel={zhCN.common.close}>
      <FilesHarness {...props} />
    </FeedbackProvider>
  );
}

describe("LC-78 refresh notice", () => {
  it.each(["network_failed", "drive_timeout"] as const)(
    "lc78_b_%s_shows_one_failure_notice_and_keeps_rows",
    async (code) => {
      const answer = deferred<void>();
      const forceSync = vi.fn<ForceSync>().mockReturnValueOnce(answer.promise);
      const listDirectory = vi.fn<DrivePort["listDirectory"]>(async ({ parentId }) => listing(parentId));
      const onPublishFeedback = vi.fn<PublishFeedback>();
      render(tree({ drivePort: { listDirectory, forceSync }, onPublishFeedback }));
      expect(await screen.findByRole("option", { name: /保留的文件/ })).toBeInTheDocument();

      fireEvent.click(screen.getByRole("button", { name: "刷新" }));
      expect(forceSync).toHaveBeenCalledExactlyOnceWith({ expectedSessionId: "session" });
      expect(screen.getByRole("option", { name: /保留的文件/ })).toBeInTheDocument();

      await act(async () => answer.reject(error(code)));
      expect(onPublishFeedback).toHaveBeenCalledExactlyOnceWith(NOTICE, "alert", undefined);
      expect(screen.getAllByRole("alert")).toHaveLength(1);
      expect(screen.getByRole("alert")).toHaveTextContent(NOTICE);
      expect(screen.getByRole("option", { name: /保留的文件/ })).toBeInTheDocument();
    },
  );

  it("lc78_b_second_press_while_notice_is_open_keeps_one_notice", async () => {
    const forceSync = vi
      .fn<ForceSync>()
      .mockRejectedValueOnce(error("network_failed"))
      .mockRejectedValueOnce(error("network_failed"));
    const drivePort: DrivePort = {
      listDirectory: async ({ parentId }) => listing(parentId),
      forceSync,
    };
    const onPublishFeedback = vi.fn<PublishFeedback>();
    render(tree({ drivePort, onPublishFeedback }));
    await screen.findByRole("option", { name: /保留的文件/ });

    fireEvent.click(screen.getByRole("button", { name: "刷新" }));
    await waitFor(() => expect(screen.getAllByRole("alert")).toHaveLength(1));
    fireEvent.click(screen.getByRole("button", { name: "刷新" }));
    await waitFor(() => expect(onPublishFeedback).toHaveBeenCalledTimes(2));

    expect(screen.getAllByRole("alert")).toHaveLength(1);
    expect(screen.getByRole("alert")).toHaveTextContent(NOTICE);
  });

  it("lc78_b_other_drive_error_codes_show_no_notice", async () => {
    const forceSync = vi.fn<ForceSync>().mockRejectedValueOnce(error("drive_not_found"));
    const drivePort: DrivePort = {
      listDirectory: async ({ parentId }) => listing(parentId),
      forceSync,
    };
    const onPublishFeedback = vi.fn<PublishFeedback>();
    render(tree({ drivePort, onPublishFeedback }));
    await screen.findByRole("option", { name: /保留的文件/ });

    fireEvent.click(screen.getByRole("button", { name: "刷新" }));
    await act(async () => undefined);

    expect(onPublishFeedback).not.toHaveBeenCalled();
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
    expect(screen.getByRole("option", { name: /保留的文件/ })).toBeInTheDocument();
  });

  it("lc78_b_answer_after_folder_change_shows_nothing", async () => {
    const answer = deferred<void>();
    const listDirectory = vi.fn<DrivePort["listDirectory"]>(async ({ parentId }) => listing(parentId));
    const drivePort: DrivePort = {
      listDirectory,
      forceSync: vi.fn<ForceSync>().mockReturnValueOnce(answer.promise),
    };
    const onPublishFeedback = vi.fn<PublishFeedback>();
    render(tree({ drivePort, onPublishFeedback }));
    await screen.findByRole("option", { name: /保留的文件/ });

    fireEvent.click(screen.getByRole("button", { name: "刷新" }));
    await waitFor(() => expect(listDirectory).toHaveBeenCalledTimes(2));
    fireEvent.doubleClick(screen.getByRole("option", { name: /子目录/ }));
    expect(await screen.findByRole("option", { name: /子目录中的文件/ })).toBeInTheDocument();

    await act(async () => answer.reject(error("network_failed")));
    expect(onPublishFeedback).not.toHaveBeenCalled();
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  });

  it("lc78_b_answer_after_session_change_shows_nothing", async () => {
    const answer = deferred<void>();
    const drivePort: DrivePort = {
      listDirectory: async ({ parentId }) => listing(parentId),
      forceSync: vi.fn<ForceSync>().mockReturnValueOnce(answer.promise),
    };
    const onPublishFeedback = vi.fn<PublishFeedback>();
    const view = render(tree({ drivePort, onPublishFeedback }));
    await screen.findByRole("option", { name: /保留的文件/ });

    fireEvent.click(screen.getByRole("button", { name: "刷新" }));
    view.rerender(tree({ drivePort, sessionId: "next-session", onPublishFeedback }));
    await act(async () => answer.reject(error("network_failed")));

    expect(onPublishFeedback).not.toHaveBeenCalled();
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  });

  it("lc78_b_answer_after_page_change_shows_nothing", async () => {
    const answer = deferred<void>();
    const drivePort: DrivePort = {
      listDirectory: async ({ parentId }) => listing(parentId),
      forceSync: vi.fn<ForceSync>().mockReturnValueOnce(answer.promise),
    };
    const onPublishFeedback = vi.fn<PublishFeedback>();
    const view = render(tree({ drivePort, onPublishFeedback }));
    await screen.findByRole("option", { name: /保留的文件/ });

    fireEvent.click(screen.getByRole("button", { name: "刷新" }));
    view.rerender(tree({ drivePort, active: false, onPublishFeedback }));
    await act(async () => answer.reject(error("network_failed")));

    expect(onPublishFeedback).not.toHaveBeenCalled();
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  });

  it("lc78_b_silent_revalidation_network_failure_shows_no_notice", async () => {
    const listDirectory = vi.fn<DrivePort["listDirectory"]>(async ({ parentId, localOnly }) => {
      if (localOnly === false) throw error("network_failed");
      return listing(parentId);
    });
    const onPublishFeedback = vi.fn<PublishFeedback>();
    render(tree({ drivePort: { listDirectory }, onPublishFeedback }));
    await screen.findByRole("option", { name: /保留的文件/ });

    fireEvent.click(screen.getByRole("button", { name: "排序" }));
    fireEvent.click(screen.getByRole("menuitemradio", { name: "名称（升序）" }));
    await waitFor(() => {
      expect(listDirectory).toHaveBeenCalledWith(expect.objectContaining({ localOnly: false }));
    });
    await act(async () => undefined);

    expect(onPublishFeedback).not.toHaveBeenCalled();
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
    expect(screen.getByRole("option", { name: /保留的文件/ })).toBeInTheDocument();
  });
});
