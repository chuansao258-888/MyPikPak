import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { expect, it } from "vitest";
import { SOURCE_LANGUAGES } from "../../src/features/player/subtitleAi/languages";

// The core compares the languages it accepts with the same file (`listen.rs`).
it("sai_r5_the_panel_offers_the_spoken_languages_the_core_knows", () => {
  const file = resolve(import.meta.dirname, "../../../specs/fixtures/playback/spoken-languages.tsv");
  expect(readFileSync(file, "utf8").trim().split(/\r?\n/)).toEqual([...SOURCE_LANGUAGES]);
});
