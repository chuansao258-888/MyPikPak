// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { PlayerPage, type PlayerPort } from "../../src/features/player";
import { createDefaultPlayerState } from "../../src/features/player/state/reducer";
import type { PlayerEvent, PlayerState } from "../../src/features/player/state/types";
import type { OpenedPlayback, PlaybackPort, PlaybackStatus } from "../../src/features/viewer";

const filmstripMocks = vi.hoisted(() => ({
  peekThumbnail: vi.fn((_entryId: string): string | null => null),
}));

vi.mock("../../src/features/viewer/components/Filmstrip", async (importOriginal) => {
  const actual = await importOriginal<Record<string, unknown>>();
  return {
    ...actual,
    peekThumbnail: filmstripMocks.peekThumbnail,
    Filmstrip: ({ items, onSelectEntry }: {
      items: { entryId: string; name: string }[];
      onSelectEntry?: (entryId: string) => void;
    }) => (
      <div data-testid="filmstrip-stub">
        {items.map((item) => (
          <button key={item.entryId} type="button" onClick={() => onSelectEntry?.(item.entryId)}>
            {item.name}
          </button>
        ))}
      </div>
    ),
  };
});

afterEach(() => {
  cleanup();
  filmstripMocks.peekThumbnail.mockReset();
  filmstripMocks.peekThumbnail.mockImplementation(() => null);
});

const items = [1, 2, 3, 4, 5].map((n) => ({
  entryId: `e-${n}`,
  name: `v${n}.mp4`,
  category: "video" as const,
}));

function openedFor(index: number, generation: number, state: PlaybackStatus = "playing"): OpenedPlayback {
  return {
    playbackId: "pb-1",
    windowId: "w-1",
    generation,
    entryId: `e-${index + 1}`,
    name: `v${index + 1}.mp4`,
    state,
    film: { items, currentIndex: index },
    resumeFromMs: null,
  };
}

function cover(): Element | null {
  return document.querySelector(".mp-player-loading-cover");
}

function harness() {
  const controlCalls: {
    input: Record<string, unknown>;
    resolve: (opened: OpenedPlayback) => void;
    reject: (err: unknown) => void;
  }[] = [];
  const posterCalls: {
    input: Record<string, unknown>;
    resolve: (blobUrl: string) => void;
    reject: (err: unknown) => void;
  }[] = [];
  const playerState: PlayerState = {
    ...createDefaultPlayerState("playing"),
    variantId: "720p",
    rate: "R1_0",
    volume: 80,
    positionMs: 198_000,
    durationMs: 4_344_000,
  };

  const port: PlaybackPort = {
    control: vi.fn((input: Record<string, unknown>) => new Promise<OpenedPlayback>((resolve, reject) => {
      controlCalls.push({ input, resolve, reject });
    })),
    close: vi.fn(async () => ({ closed: true as const })),
    requestHostAction: vi.fn(async () => ({ accepted: true, route: "viewer" as const })),
    subscribeEvents: vi.fn(() => () => undefined),
    readImage: vi.fn(async () => ({ blobUrl: "blob:img", width: 100, height: 100 })),
    readThumbnail: vi.fn((input: Record<string, unknown>) => new Promise<{ blobUrl: string }>((resolve, reject) => {
      posterCalls.push({ input, resolve: (blobUrl: string) => resolve({ blobUrl }), reject });
    })),
    release: vi.fn(),
  } as unknown as PlaybackPort;

  const playerEventListeners: ((event: PlayerEvent) => void)[] = [];
  const getInitialState = vi.fn((_key: { generation: number }) => ({ ...playerState }));
  const playerPort = {
    getInitialState,
    seek: vi.fn(async ({ positionMs }: { positionMs: number }) => ({ positionMs })),
    setRate: vi.fn(async ({ rate }: { rate: string }) => ({ rate })),
    setVolume: vi.fn(async ({ volume, muted }: { volume: number; muted: boolean }) => ({ volume, muted })),
    switchVariant: vi.fn(async ({ variantId }: { variantId: string }) => ({ variantId })),
    selectTrack: vi.fn(async () => ({})),
    pickSubtitle: vi.fn(async () => null),
    refreshStream: vi.fn(async () => openedFor(0, 1)),
    listExternalPlayers: vi.fn(async () => []),
    launchExternal: vi.fn(async () => ({ launched: true })),
    subscribePlayerEvents: vi.fn((_key: unknown, listener: (event: PlayerEvent) => void) => {
      playerEventListeners.push(listener);
      return () => {
        const i = playerEventListeners.indexOf(listener);
        if (i >= 0) playerEventListeners.splice(i, 1);
      };
    }),
  } as unknown as PlayerPort;

  const { container } = render(
    <PlayerPage
      port={port}
      playerPort={playerPort}
      entryId="e-1"
      sessionId="s-1"
      initialOpened={openedFor(0, 1)}
      initialPlayerState={playerState}
    />,
  );

  const flush = async () => {
    for (let i = 0; i < 12; i += 1) await Promise.resolve();
  };

  return {
    controlCalls,
    posterCalls,
    release: port.release as unknown as ReturnType<typeof vi.fn>,
    getInitialState,
    emitPlayerEvent: (event: PlayerEvent) => {
      act(() => {
        for (const listener of [...playerEventListeners]) listener(event);
      });
    },
    clickNext: () => fireEvent.click(container.querySelector(".mp-viewer-side-nav--next")!),
    clickPrev: () => fireEvent.click(container.querySelector(".mp-viewer-side-nav--prev")!),
    clickFilm: (entryId: string) => {
      const item = items.find((i) => i.entryId === entryId)!;
      fireEvent.click(screen.getByRole("button", { name: item.name }));
    },
    settleControl: async (index: number, opened: OpenedPlayback) => {
      await act(async () => {
        controlCalls[index]!.resolve(opened);
        await flush();
      });
    },
    rejectControl: async (index: number, err: unknown) => {
      await act(async () => {
        controlCalls[index]!.reject(err);
        await flush();
      });
    },
    settlePoster: async (index: number, blobUrl: string) => {
      await act(async () => {
        posterCalls[index]!.resolve(blobUrl);
        await flush();
      });
    },
    rejectPoster: async (index: number, err: unknown) => {
      await act(async () => {
        posterCalls[index]!.reject(err);
        await flush();
      });
    },
  };
}

describe("PERF-V1 Phase B (VWR-B16) immediate switch cover", () => {
  it("cover_visible_in_click_render", async () => {
    const h = harness();
    expect(cover()).toBeNull();
    h.clickNext();
    expect(cover()).not.toBeNull();
    expect(cover()).toHaveClass("mp-player-loading-cover--loading");
    expect(screen.getByRole("status", { name: "正在加载" })).toBeInTheDocument();
    expect(h.controlCalls).toHaveLength(1);
    await h.settleControl(0, openedFor(1, 2));
    await waitFor(() => expect(cover()).toBeNull());
  });

  it("two_serialized_switches_use_returned_generations", async () => {
    const h = harness();
    h.clickNext();
    await h.settleControl(0, openedFor(1, 2));
    h.clickNext();
    expect(h.controlCalls).toHaveLength(2);
    expect(h.controlCalls[1]!.input).toMatchObject({ action: "step_next", generation: 2 });
    await h.settleControl(1, openedFor(2, 3));
  });

  it("rapid_steps_accumulate_into_one_control", async () => {
    const h = harness();
    h.clickNext();
    h.clickNext();
    h.clickNext();
    expect(h.controlCalls).toHaveLength(1);
    await h.settleControl(0, openedFor(1, 2));
    expect(h.controlCalls).toHaveLength(2);
    expect(h.controlCalls[1]!.input).toMatchObject({
      action: "select",
      entryId: "e-4",
      playbackId: "pb-1",
      generation: 2,
    });
    await h.settleControl(1, openedFor(3, 3));
    await waitFor(() => expect(cover()).toBeNull());
  });

  it("newer_select_supersedes_pending_step", async () => {
    const h = harness();
    h.clickNext();
    h.clickPrev();
    h.clickFilm("e-3");
    expect(h.controlCalls).toHaveLength(1);
    await h.settleControl(0, openedFor(1, 2));
    expect(h.controlCalls).toHaveLength(2);
    expect(h.controlCalls[1]!.input).toMatchObject({ action: "select", entryId: "e-3", generation: 2 });
    await h.settleControl(1, openedFor(2, 3));
  });

  it("superseded_result_key_adopted_but_not_presented", async () => {
    const h = harness();
    h.clickNext();
    h.clickFilm("e-3");
    await h.settleControl(0, openedFor(1, 2));
    // The superseded result supplied the authoritative key for the next command…
    expect(h.controlCalls[1]!.input).toMatchObject({ generation: 2, action: "select", entryId: "e-3" });
    // …but its transient target was never presented (no hydrate for generation 2).
    for (const [callKey] of h.getInitialState.mock.calls) {
      expect(callKey.generation).not.toBe(2);
    }
    await h.settleControl(1, openedFor(2, 3));
    expect(h.getInitialState).toHaveBeenCalledWith(expect.objectContaining({ generation: 3 }));
    await waitFor(() => expect(cover()).toBeNull());
  });

  it("failure_clears_queue_and_restores_phase", async () => {
    const h = harness();
    h.clickNext();
    h.clickNext();
    expect(h.controlCalls).toHaveLength(1);
    await h.rejectControl(0, { code: "ipc_failed" });
    await waitFor(() => expect(cover()).toBeNull());
    expect(screen.getByTestId("player-current-time")).toHaveTextContent("3:18");
    h.clickNext();
    expect(h.controlCalls).toHaveLength(2);
    expect(h.controlCalls[1]!.input).toMatchObject({ action: "step_next", generation: 1 });
    await h.settleControl(1, openedFor(1, 2));
  });

  it("boundary_click_no_cover, UI-69 the button of that direction is off", () => {
    const h = harness();
    h.clickPrev();
    expect(cover()).toBeNull();
    expect(screen.queryByRole("status", { name: "正在加载" })).not.toBeInTheDocument();
    expect(screen.queryByText("已是第一项")).toBeNull();
    for (const button of screen.getAllByRole("button", { name: "上一项" })) expect(button).toBeDisabled();
    expect(h.controlCalls).toHaveLength(0);
  });

  it("UI-69 the item the window is going to decides which direction is off", async () => {
    const h = harness();
    const isOff = (name: string) => {
      const buttons = screen.getAllByRole<HTMLButtonElement>("button", { name });
      expect(buttons).toHaveLength(2); // On the picture and in the bar.
      expect(buttons[0]!.disabled).toBe(buttons[1]!.disabled);
      return buttons[0]!.disabled;
    };
    expect([isOff("上一项"), isOff("下一项")]).toEqual([true, false]);
    h.clickFilm("e-5");
    expect([isOff("上一项"), isOff("下一项")]).toEqual([false, true]);
    await h.settleControl(0, openedFor(4, 2));
    expect([isOff("上一项"), isOff("下一项")]).toEqual([false, true]);
    h.clickNext();
    expect(h.controlCalls).toHaveLength(1);
  });

  it("UI-69 a button that turns off under the keyboard focus hands the focus to the picture", async () => {
    const h = harness();
    h.clickFilm("e-4");
    await h.settleControl(0, openedFor(3, 2));
    const next = screen.getAllByRole("button", { name: "下一项" })[1]!;
    act(() => next.focus());
    fireEvent.click(next);
    expect(next).toBeDisabled();
    expect(screen.getByRole("main")).toHaveFocus();
    await h.settleControl(1, openedFor(4, 3));
  });

  it("poster_from_filmstrip_peek", async () => {
    const h = harness();
    filmstripMocks.peekThumbnail.mockImplementation((entryId: string) =>
      entryId === "e-2" ? "blob:filmstrip-e2" : null,
    );
    h.clickNext();
    const img = document.querySelector<HTMLImageElement>(".mp-player-loading-cover-poster img");
    expect(img).not.toBeNull();
    expect(img?.getAttribute("src")).toBe("blob:filmstrip-e2");
    expect(h.posterCalls).toHaveLength(0);
    await h.settleControl(0, openedFor(1, 2));
    expect(h.release).not.toHaveBeenCalledWith("blob:filmstrip-e2");
  });

  it("cold_poster_loads_and_released_on_supersede", async () => {
    const h = harness();
    h.clickNext();
    expect(h.posterCalls).toHaveLength(1);
    expect(h.posterCalls[0]!.input).toMatchObject({ entryId: "e-2", large: true });
    await h.settlePoster(0, "blob:cold-e2");
    const img = document.querySelector<HTMLImageElement>(".mp-player-loading-cover-poster img");
    expect(img?.getAttribute("src")).toBe("blob:cold-e2");
    h.clickFilm("e-4");
    expect(h.release).toHaveBeenCalledWith("blob:cold-e2");
    expect(h.posterCalls).toHaveLength(2);
    expect(h.posterCalls[1]!.input).toMatchObject({ entryId: "e-4", large: true });
    await h.settleControl(0, openedFor(1, 2));
    await h.settleControl(1, openedFor(3, 3));
  });

  it("late_poster_after_supersede_released", async () => {
    const h = harness();
    h.clickNext();
    h.clickFilm("e-3");
    expect(h.posterCalls[0]!.input).toMatchObject({ entryId: "e-2", large: true });
    expect(h.posterCalls[1]!.input).toMatchObject({ entryId: "e-3", large: true });
    await h.settlePoster(0, "blob:late-e2");
    expect(h.release).toHaveBeenCalledWith("blob:late-e2");
    expect(document.querySelector(".mp-player-loading-cover-poster")).toBeNull();
    await h.settleControl(0, openedFor(1, 2));
    await h.settleControl(1, openedFor(2, 3));
  });

  it("missing_thumbnail_plain_cover", async () => {
    const h = harness();
    h.clickNext();
    await h.rejectPoster(0, new Error("thumbnail failed"));
    expect(cover()).not.toBeNull();
    expect(document.querySelector(".mp-player-loading-cover-poster")).toBeNull();
    expect(screen.getByRole("status", { name: "正在加载" })).toBeInTheDocument();
    await h.settleControl(0, openedFor(1, 2));
  });

  it("cover_stays_for_new_target_when_previous_switch_starts_playing", async () => {
    const h = harness();
    // Present A→B while B is still `loading` (no port state → opened.state wins).
    h.getInitialState.mockImplementationOnce(() => undefined as unknown as PlayerState);
    h.clickNext();
    await h.settleControl(0, openedFor(1, 2, "loading"));
    expect(cover()).toHaveClass("mp-player-loading-cover--loading");

    // Click next again: a B→C control goes in flight for the new target e-3.
    h.clickNext();
    expect(h.controlCalls).toHaveLength(2);
    expect(h.controlCalls[1]!.input).toMatchObject({ action: "step_next", generation: 2 });

    // B starts playing while the B→C control is still in flight: the cover
    // must stay up for C, not be cleared by B's start.
    h.emitPlayerEvent({
      kind: "state",
      playbackId: "pb-1",
      windowId: "w-1",
      generation: 2,
      phase: "playing",
    });
    expect(cover()).not.toBeNull();
    expect(cover()).toHaveClass("mp-player-loading-cover--loading");

    await h.settleControl(1, openedFor(2, 3));
    await waitFor(() => expect(cover()).toBeNull());
  });
});
