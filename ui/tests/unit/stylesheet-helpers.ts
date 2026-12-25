import fs from "node:fs";
import path from "node:path";

/** Puts the tokens and real stylesheets of `ui/src` into the page, so that a test reads what an element gets. */
export function addStylesheets(...files: string[]): () => void {
  const style = document.head.appendChild(document.createElement("style"));
  style.textContent = ["components/styles/tokens.css", ...files]
    .map((file) => fs.readFileSync(path.resolve(import.meta.dirname, "../../src", file), "utf8")).join("\n");
  return () => style.remove();
}
