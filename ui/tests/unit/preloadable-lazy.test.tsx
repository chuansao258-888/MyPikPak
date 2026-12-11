// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { act, cleanup, render, screen } from "@testing-library/react";
import { Suspense } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { createPreloadableModule, preloadableLazy } from "../../src/app/WorkspacePages/preloadable";

afterEach(cleanup);

function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((settle) => { resolve = settle; });
  return { promise, resolve };
}

function Page({ label }: { label: string }) {
  return <div>{label}</div>;
}

describe("preloadable lazy pages", () => {
  it("renders a resolved module synchronously without its fallback", async () => {
    const source = createPreloadableModule(async () => ({ Page }));
    await act(async () => { await source.load(); });
    const PreloadedPage = preloadableLazy(source, (module) => module.Page);

    render(<Suspense fallback={<div>page fallback</div>}><PreloadedPage label="ready page" /></Suspense>);

    expect(screen.getByText("ready page")).toBeInTheDocument();
    expect(screen.queryByText("page fallback")).not.toBeInTheDocument();
  });

  it("shows its fallback until an unresolved module loads", async () => {
    const pending = deferred<{ Page: typeof Page }>();
    const source = createPreloadableModule(() => pending.promise);
    const PreloadedPage = preloadableLazy(source, (module) => module.Page);

    render(<Suspense fallback={<div>page fallback</div>}><PreloadedPage label="late page" /></Suspense>);
    expect(screen.getByText("page fallback")).toBeInTheDocument();

    await act(async () => { pending.resolve({ Page }); await pending.promise; });
    expect(screen.getByText("late page")).toBeInTheDocument();
    expect(screen.queryByText("page fallback")).not.toBeInTheDocument();
  });
});
