import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { ClipboardLinkCard } from "../../src/features/clipboard/components/ClipboardLinkCard";
import { ClipboardMagnetDialog } from "../../src/features/clipboard/components/ClipboardMagnetDialog";
import { useLinkPreview } from "../../src/features/clipboard/hooks/useLinkPreview";
import { SettingsModal, useSettings } from "../../src/features/settings";
import type { SettingsApplyStatus, SettingsPort } from "../../src/features/settings";
import type { ClipboardMagnetHit } from "../../src/domain/clipboard";
import type { CloudAdmissionItem, CloudLinkPreview } from "../../src/domain/cloud";
import { createSyntheticSettingsPort } from "../../preview/scenarios/settings";

const HIT: ClipboardMagnetHit = {
  kind: "magnet",
  grantId: "grant-cld-pv",
  fingerprint: "a1b2c3d4e5f60718293a4b5c6d7e8f9012345678",
  displayName: "演示磁力链接",
};

const COVER = "data:image/png;base64,iVBORw0KGgo=";

const PREVIEW = {
  name: "示例合集",
  size: 1073741824,
  fileCount: 3,
  isFolder: true,
  coverDataUrl: COVER,
};

const CONFIRMED: CloudAdmissionItem = {
  index: 0,
  operationId: "op-1",
  taskId: "task-1",
  errorCode: null,
  outcome: "confirmed",
  fileName: "示例合集.mkv",
  fileSize: 1073741824,
  thumbnailPreviewUrl: null,
};

describe("ClipboardLinkCard CLD-PV", () => {
  it("cld_pv_2_shows_cover_name_size_from_preview", () => {
    render(
      <ClipboardLinkCard hit={HIT} phase="confirm" admission={null} failed={false}
        preview={PREVIEW} resourceStatus="ok" />,
    );
    const card = document.querySelector(".mp-clipboard-preview");
    expect(card).toHaveAttribute("data-cover", "true");
    expect(document.querySelector(".mp-clipboard-preview-image img")).toHaveAttribute("src", COVER);
    expect(screen.getByText("示例合集")).toBeInTheDocument();
    expect(screen.getByText(/1\.0 GB/)).toHaveTextContent("3 个文件");
  });

  it("cld_pv_2_failure_keeps_plain_card", () => {
    render(
      <ClipboardLinkCard hit={HIT} phase="confirm" admission={null} failed={false}
        preview={null} resourceStatus="unknown" />,
    );
    expect(document.querySelector(".mp-clipboard-preview")).toHaveAttribute("data-cover", "false");
    expect(document.querySelector(".mp-clipboard-preview-glyph")).not.toBeNull();
    expect(screen.getByText("演示磁力链接")).toBeInTheDocument();
    expect(document.querySelector(".mp-clipboard-preview-image img")).toBeNull();
  });

  it("cld_pv_failed_result_shows_no_contradicting_size", () => {
    // beta.4 screenshot review: an ed2k display name already carries its size,
    // so a failed add (no admission) must not add 「大小未知」 next to it.
    render(
      <ClipboardLinkCard hit={{ ...HIT, kind: "ed2k", displayName: "ABW-118.mp4 · 13.8 GB" }}
        phase="result" admission={null} failed preview={null} resourceStatus="ok" />,
    );
    expect(screen.getByText("ABW-118.mp4 · 13.8 GB")).toBeInTheDocument();
    expect(screen.queryByText("大小未知")).toBeNull();
    expect(document.querySelector(".mp-clipboard-preview-status")).toHaveAttribute("data-failed", "true");
  });

  it("cld_pv_2_broken_cover_falls_back", () => {
    render(
      <ClipboardLinkCard hit={HIT} phase="confirm" admission={null} failed={false}
        preview={PREVIEW} resourceStatus="ok" />,
    );
    const image = document.querySelector(".mp-clipboard-preview-image img");
    expect(image).not.toBeNull();
    fireEvent.error(image!);
    expect(document.querySelector(".mp-clipboard-preview-image img")).toBeNull();
    expect(document.querySelector(".mp-clipboard-preview-glyph")).not.toBeNull();
    expect(screen.getByText("示例合集")).toBeInTheDocument();
  });

  it("cld_pv_7_unknown_and_failed_render_clear_states", () => {
    const { rerender } = render(
      <ClipboardLinkCard hit={HIT} phase="result"
        admission={{ ...CONFIRMED, outcome: "outcome_unknown", taskId: null }} failed={false}
        target={{ id: "folder-1", name: "电影" }} />,
    );
    expect(screen.getByText("待确认", { selector: ".mp-clipboard-link-title" })).toBeInTheDocument();
    expect(screen.getByRole("status")).toHaveTextContent("部分行结果未知");
    rerender(
      <ClipboardLinkCard hit={HIT} phase="result"
        admission={{ ...CONFIRMED, outcome: "failed", taskId: null, errorCode: "drive_space_full" }}
        failed failureReason="云盘空间不足"
        target={{ id: null, name: "全部文件" }} />,
    );
    expect(screen.getByText("添加失败", { selector: ".mp-clipboard-link-title" })).toBeInTheDocument();
    expect(screen.getByRole("status")).toHaveTextContent("云盘空间不足");
  });
});

describe("ClipboardMagnetDialog CLD-PV", () => {
  it("cld_pv_3_limited_disables_add", async () => {
    const linkPreview = vi.fn().mockResolvedValue({
      preview: PREVIEW,
      resourceStatus: "limited",
    } satisfies CloudLinkPreview);
    render(
      <ClipboardMagnetDialog hit={HIT} sessionId="s1"
        port={{ createTasks: vi.fn(), linkPreview }}
        target={{ id: null, name: "全部文件" }} onTargetChange={() => {}}
        onOpenAdvanced={() => {}} onSubmit={() => {}} onClose={() => {}} />,
    );
    expect(await screen.findByText("该资源涉及违规内容，无法保存")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "云下载" })).toBeDisabled();
    expect(screen.getByRole("button", { name: "高级添加" })).toBeDisabled();
    // The card still shows the third-party identity and the cover.
    expect(screen.getByText("示例合集")).toBeInTheDocument();
  });

  it("cld_pv_3_error_disables_add", async () => {
    const linkPreview = vi.fn().mockResolvedValue({
      preview: PREVIEW,
      resourceStatus: "error",
    } satisfies CloudLinkPreview);
    render(
      <ClipboardMagnetDialog hit={HIT} sessionId="s1"
        port={{ createTasks: vi.fn(), linkPreview }}
        target={{ id: null, name: "全部文件" }} onTargetChange={() => {}}
        onOpenAdvanced={() => {}} onSubmit={() => {}} onClose={() => {}} />,
    );
    expect(await screen.findByText("链接无效")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "云下载" })).toBeDisabled();
    expect(screen.getByRole("button", { name: "高级添加" })).toBeDisabled();
  });
});

function HookHarness({
  port,
  submitted,
  grantId = "grant-cld-pv",
}: {
  port: { linkPreview(input: { expectedSessionId: string; grantId: string }): Promise<CloudLinkPreview> };
  submitted: boolean;
  grantId?: string;
}) {
  const state = useLinkPreview({ grantId, sessionId: "s1", port, submitted });
  return <output data-testid="preview">{state.preview?.name ?? "none"}</output>;
}

describe("useLinkPreview CLD-PV", () => {
  it("cld_pv_2_submit_before_preview_drops_late_result", async () => {
    let resolve!: (value: CloudLinkPreview) => void;
    const port = {
      linkPreview: vi.fn().mockReturnValue(new Promise<CloudLinkPreview>((r) => { resolve = r; })),
    };
    const { rerender } = render(<HookHarness port={port} submitted={false} />);
    expect(port.linkPreview).toHaveBeenCalledTimes(1);
    rerender(<HookHarness port={port} submitted />);
    await act(async () => {
      resolve({ preview: PREVIEW, resourceStatus: "ok" });
    });
    expect(screen.getByTestId("preview")).toHaveTextContent("none");
  });

  it("cld_pv_2_one_request_per_grant", () => {
    const port = {
      linkPreview: vi.fn().mockResolvedValue({ preview: PREVIEW, resourceStatus: "ok" }),
    };
    const { rerender } = render(<HookHarness port={port} submitted={false} />);
    rerender(<HookHarness port={{ ...port }} submitted={false} />);
    rerender(<HookHarness port={{ ...port }} submitted={false} />);
    expect(port.linkPreview).toHaveBeenCalledTimes(1);
  });

  it("cld_pv_2_grant_swap_clears_previous_preview", async () => {
    let resolveSecond!: (value: CloudLinkPreview) => void;
    const linkPreview = vi
      .fn()
      .mockResolvedValueOnce({ preview: PREVIEW, resourceStatus: "ok" })
      .mockReturnValueOnce(
        new Promise<CloudLinkPreview>((resolve) => { resolveSecond = resolve; }),
      );
    const { rerender } = render(<HookHarness port={{ linkPreview }} submitted={false} />);
    await waitFor(() => expect(screen.getByTestId("preview")).toHaveTextContent("示例合集"));
    rerender(<HookHarness port={{ linkPreview }} submitted={false} grantId="grant-other" />);
    // PV-CR-1: the new grant starts from the plain card, not the old preview.
    expect(screen.getByTestId("preview")).toHaveTextContent("none");
    expect(linkPreview).toHaveBeenCalledTimes(2);
    await act(async () => {
      resolveSecond({ preview: { ...PREVIEW, name: "新链接" }, resourceStatus: "ok" });
    });
    expect(screen.getByTestId("preview")).toHaveTextContent("新链接");
  });
});

function SettingsHarness({ port }: { port: SettingsPort }) {
  const settings = useSettings({ port, sessionId: "s1", open: true });
  return (
    <SettingsModal open port={port} settings={settings} onClose={() => {}} />
  );
}

describe("BasicSection CLD-PV-4", () => {
  it("cld_pv_4_link_preview_toggle_persists_and_optimistic", async () => {
    const base = createSyntheticSettingsPort("default");
    const resolvers: ((value: SettingsApplyStatus) => void)[] = [];
    const port: SettingsPort = {
      ...base,
      update: (input) => {
        if (input.key === "general.link_preview") {
          return new Promise((resolve) => { resolvers.push(resolve); });
        }
        return base.update(input);
      },
    };
    render(<SettingsHarness port={port} />);
    const toggle = await screen.findByRole("switch", { name: "保存前预览链接内容" });
    expect(toggle).toHaveAttribute("aria-checked", "true");

    fireEvent.click(toggle);
    // UX-01: the switch flips in the same frame, before the backend answers.
    expect(toggle).toHaveAttribute("aria-checked", "false");
    await act(async () => {
      resolvers[0]!({ status: "applied", value: { kind: "bool", value: false } });
    });
    await waitFor(() => expect(toggle).not.toHaveAttribute("aria-busy", "true"));
    expect(screen.queryByText("已保存")).toBeNull();
    expect(toggle).toHaveAttribute("aria-checked", "false");

    // A failed save rolls the optimistic flip back to the committed value.
    fireEvent.click(toggle);
    expect(toggle).toHaveAttribute("aria-checked", "true");
    await act(async () => {
      resolvers[1]!({ status: "storage_failed" });
    });
    await waitFor(() => expect(toggle).toHaveAttribute("aria-checked", "false"));
  });
});
