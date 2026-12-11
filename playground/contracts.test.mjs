import assert from "node:assert/strict";
import fs from "node:fs";
import test from "node:test";

test("the static entry point has no inline code or upload endpoint", () => {
  const html = fs.readFileSync(new URL("index.html", import.meta.url), "utf8");
  assert.match(html, /Content-Security-Policy/);
  assert.doesNotMatch(html, /<style|\son\w+=|<script(?![^>]*\bsrc=)/i);
  assert.match(html, /form-action 'none'/);
});

test("the docs use the playground's palette in both themes", () => {
  const css = fs.readFileSync(new URL("style.css", import.meta.url), "utf8");
  const docs = fs.readFileSync(new URL("../docs/assets/docs-tokens.css", import.meta.url), "utf8");
  const block = (selector) => css.slice(css.indexOf(`${selector} {`)).split("}")[0];
  const value = (text, name) => text.match(new RegExp(`--${name}:\\s*(#[0-9a-f]{6})`, "i"))?.[1];
  const pairs = {
    paper: "ground",
    ink: "ink",
    accent: "accent",
    brand: "paper",
    wash: "wash",
    line: "line",
    muted: "muted",
  };
  for (const [theme, selector, suffix] of [
    ["light", ":root", ""],
    ["dark", ':root[data-theme="dark"]', "-dark"],
  ]) {
    for (const [doc, playground] of Object.entries(pairs)) {
      const expected = value(block(selector), playground);
      assert.ok(expected, `${theme} --${playground}`);
      assert.equal(value(docs, `docs-${doc}${suffix}`), expected, `${theme} --docs-${doc}${suffix}`);
    }
  }
});
