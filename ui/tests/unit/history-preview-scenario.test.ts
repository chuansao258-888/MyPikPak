import { expect, it } from "vitest";
import { createSyntheticHistoryPort } from "../../preview/scenarios/history";

it("history-error fails the initial load burst and lets a later user retry succeed", async () => {
  const port = createSyntheticHistoryPort("history-error");
  const input = { filter: "all" as const, expectedSessionId: "session-1" };

  const firstLoad = port.list(input);
  const strictModeLoad = port.list(input);
  await expect(firstLoad).rejects.toMatchObject({ code: "storage_failed" });
  await expect(strictModeLoad).rejects.toMatchObject({ code: "storage_failed" });
  await Promise.resolve();

  await expect(port.list(input)).resolves.toMatchObject({
    entries: expect.arrayContaining([expect.objectContaining({ name: "展览记录.mp4" })]),
  });
});
