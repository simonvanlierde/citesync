import { expect } from "@playwright/test";

// Opens a <details> with the keyboard. A mouse click can miss: the page shifts when the converter
// finishes loading, and Firefox can apply that shift between mousedown and mouseup, so the click
// lands outside the summary.
export async function openDisclosure(details) {
  const summary = details.locator(":scope > summary");
  await expect(summary).toBeVisible();
  await summary.press("Enter");
  await expect(details).toHaveJSProperty("open", true);
}

// Opens a workbench tool from the keyboard through its tab, and waits for its panel.
export async function openTool(panel) {
  const id = await panel.getAttribute("id");
  const tab = panel.page().locator(`[role="tab"][aria-controls="${id}"]`);
  await tab.press("Enter");
  await expect(tab).toHaveAttribute("aria-selected", "true");
  await expect(panel).toBeVisible();
}
