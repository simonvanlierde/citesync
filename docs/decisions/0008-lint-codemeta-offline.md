# 0008. Lint many CodeMeta files offline

- Status: accepted
- Date: 2026-12-01

This record describes the original CodeMeta design. The [extension](#extension-to-other-metadata-files) applies it to other formats.

## Context

Corpora hold thousands of `codemeta.json` files, and their maintainers want to find misspelt or foreign terms without a source file, a config or a network ([codemeta#368](https://github.com/codemeta/codemeta/issues/368), [#162](https://github.com/simonvanlierde/citesync/issues/162)). `citesync check` compares files in one repository against each other. It doesn't fit a corpus.

## Decision

Add `citesync lint`. It reads each file as compact JSON-LD and compares its keys with the term lists of the vendored [codemeta-drift](0002-vendored-mapping.md) exports, and their values with the exports' term ranges and class parents, in one pass over the keys. It needs no RDF expansion and no bundled contexts.

Run it in one process, without parallelism, until the benchmark misses its budget:

- 10,000 files in 3 s or less, about 300 µs a file.
- One file in 70 ms or less.

`just bench-lint` measures both.

Two options were rejected:

- **SHACL.** It needs the JSON-LD expanded to RDF, with the contexts bundled. [rocrate-validator](https://github.com/crs4/rocrate-validator/pull/224) takes about 0.7 s for a small crate, even warm. That is about 2 hours for 10,000 files.
- **JSON Schema.** It can't express schema.org's lenient "or Text" fallback cleanly. The schema codefair uses was too strict in the codemeta#368 thread.

The value checks are two lenient rules, since the schema.org data model treats ranges as guidelines: `wrong-type` (error) and `text-not-object` (warning). `check` runs them too.

## Consequences

- `lint` runs the per-file CodeMeta rules `check` runs: `unknown-term`, `foreign-term`, `wrong-type`, `text-not-object`, `role-dangling` and `unreadable`. It has no cross-file comparison, no config and no `ignore` list.
- `lint` also reads a file with no CodeMeta context when its inline `@context` sets `@vocab` to schema.org, as CodeMeta 4.0 with a `context-not-codemeta` warning. Aggregators such as NASA HSSI publish records this way. `check` still refuses them, since `write` would replace the inline context.
- A bad file gives a finding and the batch goes on. Only an `unreadable` finding carries a line and column, from the JSON parser.
- `--format jsonl` accepts paths and prints one object per file as it goes, without keeping any previous findings. Exact deduplication retains path names, and a directory walk sorts each directory's entries.
- If the benchmark misses its budget, parallelism is the first fix. Record it in a new decision.

## Extension to other metadata files

The same command now checks every metadata format citesync can read. Directory discovery uses registered filenames. Explicit paths with other names still read as CodeMeta, for corpora that use record IDs as filenames.

The command uses the existing readers and reports only findings that can be determined from one file. It neither looks for a source nor checks exports that depend on one. The CodeMeta performance budget above still applies.
