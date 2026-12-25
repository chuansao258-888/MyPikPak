import { expect, it } from "vitest";
import { resolveMessage, zhCN } from "../../src/locales/zh-CN";

it("LC-36 maps both torrent errors to their user-facing sentences", () => {
  expect(zhCN.cloud.errorText("torrent_invalid")).toBe("无法读取这个种子文件，请换一个文件。");
  expect(zhCN.cloud.errorText("torrent_too_large")).toBe("种子文件超过 10 MB。");
  expect(zhCN.cloud.errorKey("torrent_invalid")).toBe("cloud.torrent_invalid");
  expect(zhCN.cloud.errorKey("torrent_too_large")).toBe("cloud.torrent_too_large");
  expect(resolveMessage("cloud.torrent_invalid")).toBe("无法读取这个种子文件，请换一个文件。");
  expect(resolveMessage("cloud.torrent_too_large")).toBe("种子文件超过 10 MB。");
});

it("K5 a file dialog that did not open has its own sentence", () => {
  const text = "无法打开选择文件的窗口，请重试。";
  expect(resolveMessage("ipc.file_dialog_unavailable")).toBe(text);
  expect(zhCN.cloud.errorText("file_dialog_unavailable")).toBe(text);
});
