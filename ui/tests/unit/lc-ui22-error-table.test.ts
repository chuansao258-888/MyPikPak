import { expect, it } from "vitest";
import { reason } from "../../src/features/library/components/ScrapeRow";
import { resolveMessage } from "../../src/locales/zh-CN";

it("UI-22 写入未完成 maps drive_not_found through the shared error table", () => {
  const text = reason("drive_not_found", "replace");
  expect(text).toBe(resolveMessage("drive.not_found"));
  expect(text).not.toContain("drive_not_found");
});

it("UI-22 an unknown code gets a general sentence, never the code", () => {
  const text = reason("brand_new_failure_code", "upload");
  expect(text).toBe("写入未完成，请重试。");
  expect(text).not.toContain("brand_new_failure_code");
});

it("UI-22 a messageKey input resolves through the same table", () => {
  expect(reason("library.scrape.source_unavailable")).toBe("来源暂时不可用");
});


it("lc85 login required text", () => {
  expect(reason("scrape_login_required")).toBe("JavDB 要登录才能看这类作品");
  expect(reason("library.scrape.login_required")).toBe("JavDB 要登录才能看这类作品");
});
