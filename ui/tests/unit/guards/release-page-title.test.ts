// @vitest-environment node
import path from "node:path";
import { build, type Rolldown } from "vite";
import { expect, it } from "vitest";
import { UI_ROOT } from "./guard-helpers";

// LC-3: WebView2 and the accessibility tree read the page title, not the native window title.
// The real app build config turns the HTML entries into the release pages; the script entries are
// stubbed, because only the HTML matters here.
it("LC-3 the built release pages carry the product name without the Dev suffix", async () => {
  const output = await build({
    configFile: path.join(UI_ROOT, "vite.config.ts"),
    mode: "app",
    logLevel: "silent",
    build: { write: false },
    plugins: [{
      name: "stub-entries",
      enforce: "pre",
      load: (id) => /\/src\/(?:main|viewerMain)\.tsx$/.test(id.replaceAll("\\", "/")) ? "export {};" : null,
    }],
  }) as Rolldown.RolldownOutput;
  const titles = Object.fromEntries(output.output
    .filter((file) => file.type === "asset" && file.fileName.endsWith(".html"))
    .map((file) => [file.fileName, /<title>([^<]*)<\/title>/.exec(String((file as Rolldown.OutputAsset).source))?.[1]]));
  expect(titles).toEqual({ "index.html": "MyPikPak", "viewer.html": "MyPikPak 查看器" });
}, 30_000);
