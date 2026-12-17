import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { BatchConfirmDialog, Button, Dialog } from "../../src/components";
import { ConfirmDialog, type ConfirmDialogTier } from "../../src/components/ConfirmDialog";

afterEach(cleanup);

function footerButtons(): HTMLButtonElement[] {
  const footer = document.querySelector(".mp-dialog-footer");
  expect(footer).not.toBeNull();
  return Array.from(footer!.querySelectorAll("button"));
}

it("confirm_dialog_tiers_button_order", () => {
  const tiers: Array<{
    tier: ConfirmDialogTier;
    confirmVariant: "primary" | "secondary";
    dangerTint: boolean;
    needsAck: boolean;
  }> = [
    { tier: "light", confirmVariant: "primary", dangerTint: false, needsAck: false },
    { tier: "destructive", confirmVariant: "secondary", dangerTint: true, needsAck: false },
    { tier: "irreversible", confirmVariant: "secondary", dangerTint: true, needsAck: true },
  ];

  for (const { tier, confirmVariant, dangerTint, needsAck } of tiers) {
    const onConfirm = vi.fn();
    const onClose = vi.fn();
    render(
      <ConfirmDialog
        open
        tier={tier}
        title={`${tier} title`}
        body={`${tier} body`}
        confirmLabel={`${tier} confirm`}
        cancelLabel="Cancel"
        acknowledgementLabel="I understand"
        onConfirm={onConfirm}
        onClose={onClose}
      />,
    );
    const [cancel, confirm] = footerButtons();
    expect(cancel, `${tier} cancel exists`).toBeTruthy();
    expect(confirm, `${tier} confirm exists`).toBeTruthy();
    expect(cancel!.textContent).toBe("Cancel");
    expect(confirm!.textContent).toBe(`${tier} confirm`);
    expect(cancel!.className).toContain("mp-btn--secondary");
    expect(cancel!.className).not.toContain("mp-btn--danger-tint");
    expect(confirm!.className).toContain(`mp-btn--${confirmVariant}`);
    if (dangerTint) expect(confirm!.className).toContain("mp-btn--danger-tint");
    else expect(confirm!.className).not.toContain("mp-btn--danger-tint");

    if (needsAck) {
      expect(confirm).toBeDisabled();
      expect(onConfirm).not.toHaveBeenCalled();
    } else {
      expect(confirm).toBeEnabled();
      fireEvent.click(confirm!);
      expect(onConfirm).toHaveBeenCalledTimes(1);
    }
    fireEvent.click(cancel!);
    expect(onClose).toHaveBeenCalledTimes(1);
    cleanup();
  }
});

it("confirm_dialog_irreversible_requires_explicit_action", () => {
  const onConfirm = vi.fn();
  const onClose = vi.fn();
  render(
    <ConfirmDialog
      open
      tier="irreversible"
      title="Permanent delete"
      body="This cannot be undone."
      confirmLabel="Delete forever"
      cancelLabel="Keep"
      acknowledgementLabel="I understand this cannot be undone"
      onConfirm={onConfirm}
      onClose={onClose}
    />,
  );

  const confirm = screen.getByRole("button", { name: "Delete forever" });
  expect(confirm).toBeDisabled();
  expect(confirm).not.toHaveFocus();
  fireEvent.click(confirm);
  expect(onConfirm).not.toHaveBeenCalled();

  const dialog = screen.getByRole("dialog");
  fireEvent.keyDown(dialog, { key: "Escape" });
  expect(onConfirm).not.toHaveBeenCalled();
  expect(onClose).toHaveBeenCalledTimes(1);

  const checkbox = screen.getByRole("checkbox", { name: "I understand this cannot be undone" });
  expect(checkbox).not.toBeChecked();
  fireEvent.click(checkbox);
  expect(checkbox).toBeChecked();
  expect(confirm).toBeEnabled();
  fireEvent.click(confirm);
  expect(onConfirm).toHaveBeenCalledTimes(1);
});

it("batch_confirm_wraps_confirm_dialog", () => {
  const items = [
    { id: "a", name: "Known.bin", sizeBytes: 1024 },
    { id: "b", name: "Unknown.bin", sizeBytes: null },
  ];
  const onConfirm = vi.fn();
  render(
    <BatchConfirmDialog
      open
      danger
      title="Move to trash"
      cancelLabel="Cancel"
      confirmLabel="Move to trash"
      removeLabel="Remove"
      countText={(count) => `${count} items`}
      sizeUnknownText={(count) => `${count} unknown`}
      items={items}
      onClose={vi.fn()}
      onConfirm={onConfirm}
    />,
  );

  const dialog = screen.getByRole("dialog");
  expect(dialog.className).toContain("mp-confirm-dialog");
  expect(dialog.className).toContain("mp-confirm-dialog--destructive");
  expect(dialog.className).toContain("mp-batch-confirm");
  expect(within(dialog).getByText("2 items · 1.0 KB · 1 unknown")).toBeVisible();
  let [cancel, confirm] = footerButtons();
  expect(cancel!.className).not.toContain("mp-btn--danger-tint");
  expect(confirm!.className).toContain("mp-btn--secondary");
  expect(confirm!.className).toContain("mp-btn--danger-tint");

  fireEvent.click(within(dialog).getByRole("button", { name: "Remove Known.bin" }));
  expect(within(dialog).getByText("1 items · 1 unknown")).toBeVisible();
  fireEvent.click(confirm!);
  expect(onConfirm).toHaveBeenCalledExactlyOnceWith([items[1]]);

  cleanup();
  render(
    <BatchConfirmDialog
      open
      title="Copy here"
      cancelLabel="Cancel"
      confirmLabel="Copy here"
      removeLabel="Remove"
      countText={(count) => `${count} items`}
      sizeUnknownText={(count) => `${count} unknown`}
      items={items}
      onClose={vi.fn()}
      onConfirm={vi.fn()}
    />,
  );
  [cancel, confirm] = footerButtons();
  expect(screen.getByRole("dialog").className).toContain("mp-confirm-dialog--light");
  expect(cancel!.className).not.toContain("mp-btn--danger-tint");
  expect(confirm!.className).toContain("mp-btn--primary");
  expect(confirm!.className).not.toContain("mp-btn--danger-tint");
});

it("dialog_hosts_details_and_picker_content", () => {
  const onDetailsClose = vi.fn();
  render(
    <Dialog
      open
      labelledBy="host-details-title"
      className="mp-dialog--details"
      panelData={{ "data-dialog": "file-detail" }}
      surfaceClassName="mp-detail-content"
      closeLabel="关闭"
      title={<h2 id="host-details-title">Details</h2>}
      body={<div className="mp-detail-meta"><p>clip.mp4</p><p>1.5 KB</p></div>}
      onClose={onDetailsClose}
    />,
  );
  const details = screen.getByRole("dialog");
  expect(details).toHaveAttribute("data-dialog", "file-detail");
  expect(details.className).toContain("mp-dialog--details");
  expect(details.querySelector(".mp-dialog-surface.mp-detail-content")).not.toBeNull();
  expect(screen.getByRole("heading", { name: "Details" })).toBeVisible();
  expect(screen.getByText("clip.mp4")).toBeVisible();
  fireEvent.click(screen.getByRole("button", { name: "关闭" }));
  expect(onDetailsClose).toHaveBeenCalledTimes(1);

  cleanup();
  const onPickerClose = vi.fn();
  const onPickerConfirm = vi.fn();
  render(
    <Dialog
      open
      labelledBy="host-picker-title"
      className="mp-download-dialog"
      panelData={{ "data-dialog": "download-picker" }}
      surfaceClassName=""
      title={<h2 id="host-picker-title">Download</h2>}
      bodyClassName="mp-download-body"
      body={<div><span>Destination</span><span>Desktop</span></div>}
      footer={
        <>
          <Button variant="secondary" data-dialog-cancel>Cancel</Button>
          <Button variant="primary" onClick={onPickerConfirm}>Download</Button>
        </>
      }
      onClose={onPickerClose}
    />,
  );
  const picker = screen.getByRole("dialog");
  expect(picker).toHaveAttribute("data-dialog", "download-picker");
  expect(picker.querySelector(".mp-dialog-surface")).not.toBeNull();
  expect(picker.querySelector(".mp-dialog-body.mp-download-body")).not.toBeNull();
  expect(screen.getByRole("heading", { name: "Download" })).toBeVisible();
  expect(screen.getByText("Desktop")).toBeVisible();
  fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
  expect(onPickerClose).toHaveBeenCalledTimes(1);
  fireEvent.click(screen.getByRole("button", { name: "Download" }));
  expect(onPickerConfirm).toHaveBeenCalledTimes(1);
});
