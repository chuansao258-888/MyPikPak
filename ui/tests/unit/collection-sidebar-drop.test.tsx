import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { useCollectionSidebarDrop } from "../../src/app/hooks/useCollectionSidebarDrop";
import { NavigationItem } from "../../src/components";
import { zhCN } from "../../src/locales/zh-CN";

const MIME = "application/x-mypikpak-collection";

function Host({ onOpenPicker }: { onOpenPicker: (ids: string[]) => void }) {
  useCollectionSidebarDrop(onOpenPicker);
  return <NavigationItem label={zhCN.shell.navLibrary} icon="collection" />;
}

describe("dropping entries on 影库", () => {
  it("cons_r16_sidebar_drop_target_is_a_state_of_the_nav_item", () => {
    const onOpenPicker = vi.fn();
    const { unmount } = render(<Host onOpenPicker={onOpenPicker} />);
    const item = screen.getByRole("button", { name: zhCN.shell.navLibrary });
    const dataTransfer = { types: [MIME], dropEffect: "none", getData: () => JSON.stringify({ kind: "entries", entryIds: ["a", "b"] }) };

    fireEvent.dragOver(item, { dataTransfer: { ...dataTransfer, types: ["text/plain"] } });
    expect(item).not.toHaveAttribute("data-collections-drop");

    fireEvent.dragOver(item, { dataTransfer });
    expect(item).toHaveAttribute("data-collections-drop", "true");
    // The look belongs to the component sheet (sidebar.css); the hook writes no style.
    expect(item.getAttribute("style") ?? "").toBe("");

    fireEvent.dragLeave(item, { relatedTarget: document.body });
    expect(item).not.toHaveAttribute("data-collections-drop");

    fireEvent.dragOver(item, { dataTransfer });
    fireEvent.drop(item, { dataTransfer });
    expect(item).not.toHaveAttribute("data-collections-drop");
    expect(onOpenPicker).toHaveBeenCalledExactlyOnceWith(["a", "b"]);

    fireEvent.dragOver(item, { dataTransfer });
    unmount();
    expect(item).not.toHaveAttribute("data-collections-drop");
  });
});
