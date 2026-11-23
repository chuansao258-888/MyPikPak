import { fireEvent, render, screen, within } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { BatchConfirmDialog } from "../../src/components";

it("removing an item updates the count and known total while preserving unknown sizes", () => {
  const confirm = vi.fn();
  const items = [{ id: "a", name: "Known", sizeBytes: 1024 }, { id: "b", name: "Unknown", sizeBytes: null }];
  render(<BatchConfirmDialog open title="Confirm" cancelLabel="Cancel" confirmLabel="Submit" removeLabel="Remove"
    countText={(count) => `${count} items`} sizeUnknownText={(count) => `${count} unknown`} items={items}
    onClose={vi.fn()} onConfirm={confirm} />);
  const dialog = within(screen.getByRole("dialog"));
  expect(dialog.getByText("2 items · 1.0 KB · 1 unknown")).toBeVisible();
  fireEvent.click(dialog.getByRole("button", { name: "Remove Known" }));
  expect(dialog.getByText("1 items · 1 unknown")).toBeVisible();
  fireEvent.click(dialog.getByRole("button", { name: "Submit" }));
  expect(confirm).toHaveBeenCalledExactlyOnceWith([items[1]]);
});
