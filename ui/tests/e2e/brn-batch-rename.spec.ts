import { expect, test } from "@playwright/test";
import { open, signIn } from "./fe01-geometry-helpers";

for (const [width, height] of [[1440, 900], [980, 700]] as const) {
  test(`BRN batch rename: multi-select, numbering preview, run and undo at ${width}`, async ({ page }) => {
    await open(page, width, height, "brn");
    await signIn(page, 16);

    const options = page.getByRole("option");
    const first = options.nth(0);
    const second = options.nth(1);
    const firstName = (await first.innerText()).split("\n")[0]!.trim();
    const secondName = (await second.innerText()).split("\n")[0]!.trim();
    await first.click();
    await second.click({ modifiers: ["Control"] });

    await page.getByRole("button", { name: "批量重命名…" }).click();
    const dialog = page.getByRole("dialog", { name: "批量重命名" });
    await expect(dialog).toBeVisible();

    // BRN-02: the dialog never leaves the viewport at either width.
    const box = (await dialog.boundingBox())!;
    expect(box.x).toBeGreaterThanOrEqual(0);
    expect(box.y).toBeGreaterThanOrEqual(0);
    expect(box.x + box.width).toBeLessThanOrEqual(width);
    expect(box.y + box.height).toBeLessThanOrEqual(height);

    // BRN-03: the default numbering template previews both rows.
    await dialog.getByRole("button", { name: "编号" }).click();
    await expect(dialog.getByRole("grid")).toBeVisible();
    await expect(dialog.getByText("编号 {name} {n}，从 1 起，步长 1")).toBeVisible();
    const numberedName = (name: string, index: number) => {
      const dot = name.lastIndexOf(".");
      return dot > 0 ? `${name.slice(0, dot)} ${index}${name.slice(dot)}` : `${name} ${index}`;
    };
    const previewRows = dialog.getByRole("grid").locator("tbody tr");
    await expect(previewRows.nth(0).locator("td").nth(2)).toHaveText(numberedName(firstName, 1));
    await expect(previewRows.nth(1).locator("td").nth(2)).toHaveText(numberedName(secondName, 2));
    await expect(dialog.getByText("可执行").first()).toBeVisible();
    const runButton = dialog.getByRole("button", { name: "重命名 2 项" });
    await expect(runButton).toBeEnabled();
    await runButton.click();

    // BRN-06/BRN-07: completion notice carries Undo.
    const undo = page.getByRole("button", { name: "撤销" });
    await expect(undo).toBeVisible();
    await expect(page.getByText("已重命名 2 项", { exact: true })).toBeVisible();

    await undo.click();
    await expect(page.getByRole("button", { name: "撤销" })).toHaveCount(0);
    await expect(page.getByText("已撤销 2 项", { exact: true })).toBeVisible();
    await expect(page.getByRole("option", { name: new RegExp(firstName.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")) })).toBeVisible();
    await expect(page.getByRole("option", { name: new RegExp(secondName.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")) })).toBeVisible();
  });
}
