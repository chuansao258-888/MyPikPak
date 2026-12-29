// CLD-POP/LNK preview harness (dev only): renders the popup surface with a
// synthetic port so the design gate can capture every popup state.
// ?clipPopup=<kind> where kind = ed2k | magnet | thunder | ftp | summary | fail |
// cover | off | nocover | long | limited | error | share | share-pass |
// share-saved | share-gone | share-error | share-partial | share-unknown.
import { useEffect, useMemo, useState } from "react";
import { ClipPopupView } from "../src/features/clipboard";
import { useCloudTarget } from "../src/features/cloud-downloads";
import { type ClipPopupPayload } from "../src/domain/clipboard";
import { SHARE_PREVIEW_KINDS, createSyntheticClipSharePort } from "./scenarios/clipboard";
import cover from "../src/assets/wallpaper-paper-hills.webp";

const LONG_NAME = "ABW-118 演示合集 超长标题用于检查卡片内的换行与截断是否保持在边缘内不会溢出到窗口之外 这是一个八十字符左右的名称";
const FOLDERS = Array.from({ length: 8 }, (_, index) => ({
  id: `preview-folder-${index + 1}`,
  name: `演示文件夹 ${index + 1}`,
}));

const ITEMS = {
  ed2k: { kind: "ed2k", displayName: "ABW-118.mp4 · 13.8 GB" },
  magnet: { kind: "magnet", displayName: "演示磁力链接" },
  thunder: { kind: "thunder", displayName: "example.com" },
  ftp: { kind: "ftp", displayName: "files.example.org" },
  long: { kind: "magnet", displayName: LONG_NAME },
  ed2k2: { kind: "ed2k", displayName: "ABW-117.mkv · 9.2 GB" },
  magnet2: { kind: "magnet", displayName: "演示磁力链接 B" },
  ftp2: { kind: "ftp", displayName: "mirrors.example.net" },
} as const;

function isShareKind(kind: string): boolean {
  return SHARE_PREVIEW_KINDS.has(kind);
}

function payloadFor(kind: string): ClipPopupPayload {
  if (isShareKind(kind)) {
    return {
      sessionId: "preview",
      summary: false,
      items: [],
      share: { grantId: `preview-${kind}`, hasPasscode: kind === "share-pass" },
    };
  }
  const keys = kind === "summary"
    ? ["ed2k", "magnet", "thunder", "ftp", "ed2k2", "magnet2", "ftp2"]
    : [kind === "fail" ? "ed2k" : kind in ITEMS ? kind : "ed2k"];
  return {
    sessionId: "preview",
    summary: kind === "summary",
    items: keys.map((key, index) => {
      const item = ITEMS[key as keyof typeof ITEMS] ?? ITEMS.ed2k;
      return { kind: item.kind, grantId: `preview-grant-${index}`, fingerprint: `fp${index}`, displayName: item.displayName };
    }),
  };
}

export function ClipPopupPreview({ kind }: { kind: string }) {
  const cloudTarget = useCloudTarget("preview");
  const payload = useMemo(() => payloadFor(kind), [kind]);
  const sharePort = useMemo(() => createSyntheticClipSharePort(kind), [kind]);
  const [handedOver, setHandedOver] = useState(false);
  useEffect(() => {
    document.documentElement.classList.add("mp-clip-popup-body");
    document.body.classList.add("mp-clip-popup-body");
  }, []);
  if (handedOver) {
    return <p className="mp-clip-popup-loading" data-testid="popup-handed-over">ok</p>;
  }
  return (
    <ClipPopupView
      payload={payload}
      sessionId="preview"
      target={cloudTarget.target}
      onTargetChange={cloudTarget.setTarget}
      onHandOver={async () => {
        if (kind === "fail") {
          throw new Error("hand_over_refused");
        }
        await new Promise((resolve) => setTimeout(resolve, 40));
      }}
      port={{
        linkPreview: async () => {
          await new Promise((resolve) => setTimeout(resolve, 150));
          const preview = {
            name: kind === "long" ? LONG_NAME : "ABW-118 演示合集",
            size: 14799165823,
            fileCount: 3,
            isFolder: true,
            coverDataUrl: kind === "nocover" || kind === "off" ? null : (cover as string | null),
          };
          if (kind === "limited") return { preview, resourceStatus: "limited" as const };
          if (kind === "error") return { preview, resourceStatus: "error" as const };
          if (kind === "off") return { preview: null, resourceStatus: "ok" as const };
          return { preview, resourceStatus: "ok" as const };
        },
        createTasks: async (input) => {
          await new Promise((resolve) => setTimeout(resolve, 300));
          if (kind === "fail") {
            return input.lines.map((line) => ({
              index: line.index, operationId: line.operationId, taskId: null,
              errorCode: "drive_space_full", outcome: "failed" as const,
              fileName: null, fileSize: null, thumbnailPreviewUrl: null,
            }));
          }
          return input.lines.map((line) => ({
            index: line.index, operationId: line.operationId, taskId: `task-${line.index}`, errorCode: null,
            outcome: "confirmed" as const, fileName: "ABW-118.mp4", fileSize: 14799165823, thumbnailPreviewUrl: cover,
          }));
        },
      }}
      listFolders={async ({ parentId }) => ({
        items: parentId === null ? FOLDERS : [],
        nextCursor: null,
      })}
      sharePort={sharePort}
      onOpenFolder={() => undefined}
      onClose={() => setHandedOver(true)}
      onOpenMain={() => undefined}
    />
  );
}
