import { expect, test } from "@playwright/test";

test("the keyboard picker and native select stay in sync without the converter", async ({ page }) => {
  await page.route("https://cdn.jsdelivr.net/**", (route) => route.abort());
  await page.goto("/");
  const search = page.getByRole("combobox", { name: "Input filename" });
  await search.fill("py");
  const list = page.getByRole("listbox", { name: "Input filename" });
  await expect(list.getByRole("option")).toHaveText(["METADATA", "PKG-INFO", "pyproject.toml"]);
  await search.press("Enter");
  const select = page.locator("#source-format");
  await expect(select).toHaveValue("pyproject.toml");
  await expect(search).toHaveValue("pyproject.toml");

  await select.evaluate((element) => {
    element.value = "Cargo.toml";
  });
  await expect(search).toHaveValue("Cargo.toml");
  await expect(search).toHaveAttribute("aria-expanded", "false");
});
