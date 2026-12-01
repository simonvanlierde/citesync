import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const css = readFileSync(new URL("./style.css", import.meta.url), "utf8");

function luminance(hex) {
  const [r, g, b] = [1, 3, 5].map((i) => {
    const c = Number.parseInt(hex.slice(i, i + 2), 16) / 255;
    return c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

function contrast(a, b) {
  const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x);
  return (hi + 0.05) / (lo + 0.05);
}

test("a form control's edge has 3:1 against the paper in every theme (WCAG 1.4.11)", () => {
  // Each theme block sets both tokens: light, dark by system setting, dark by choice.
  const blocks = css.split(/:root[^{]*\{/).slice(1);
  const themes = blocks
    .map((block) => ({
      control: block.match(/--control:\s*(#[0-9a-f]{6})/i)?.[1],
      paper: block.match(/--paper:\s*(#[0-9a-f]{6})/i)?.[1],
    }))
    .filter((theme) => theme.control && theme.paper);
  assert.equal(themes.length, 3);
  for (const { control, paper } of themes) {
    assert.ok(contrast(control, paper) >= 3, `${control} on ${paper}`);
  }
});
