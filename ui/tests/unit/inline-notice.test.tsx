import fs from "node:fs";
import path from "node:path";
import { render, screen } from "@testing-library/react";
import postcss from "postcss";
import { describe, expect, it } from "vitest";
import { InlineNotice } from "../../src/components";

const sheet = postcss.parse(fs.readFileSync(path.resolve(import.meta.dirname, "../../src/components/styles/components/notice-card.css"), "utf8"));

function fontSizes(): string[] {
  const sizes: string[] = [];
  sheet.walkRules(/^\.mp-notice-card(?:\.mp-inline-notice--sm)?$/, (rule) => {
    rule.walkDecls("font-size", (declaration) => { sizes.push(`${rule.selector} ${declaration.value}`); });
  });
  return sizes;
}

describe("InlineNotice size (CONS-R16)", () => {
  const card = (message: string) => screen.getByText(message).closest<HTMLElement>(".mp-inline-notice")!;

  it("cons_r16_inline_notice_small_text_is_a_component_size", () => {
    render(<><InlineNotice message="默认" /><InlineNotice size="sm" className="mp-demo" message="小号" /></>);
    expect(card("默认")).not.toHaveClass("mp-inline-notice--sm");
    expect(card("小号")).toHaveClass("mp-notice-card", "mp-inline-notice--sm", "mp-demo");
    expect(fontSizes()).toEqual([
      ".mp-notice-card var(--font-size-14)",
      ".mp-notice-card.mp-inline-notice--sm var(--font-size-12)",
    ]);
  });
});
