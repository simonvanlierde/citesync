import assert from "node:assert/strict";
import test from "node:test";
import { propertyLines } from "./locations.mjs";

test("source links use unique property tokens, not strings or ambiguous repeats", () => {
  const source =
    '{\n  "note": "\\"fake\\": true",\n  "esc\\u0061ped"\n    : "duplicate",\n  "duplicate": 1,\n  "nested": {"duplicate": 2}\n}';
  const lines = propertyLines(source, ["note", "escaped", "fake", "duplicate"]);
  assert.equal(lines.get("note"), 2);
  assert.equal(lines.get("escaped"), 3);
  assert.equal(lines.get("fake"), undefined);
  assert.equal(lines.get("duplicate"), undefined);
});
