# 0008. Lint many codemeta.json files without a source

- Status: accepted
- Date: 2026-12-01

## Context

`check` compares a repository's files with one source, so it needs that source and checks one repository per run. People who curate many CodeMeta records, such as a registry or a harvester, asked in [codemeta#368](https://github.com/codemeta/codemeta/issues/368) for one offline tool that checks thousands of `codemeta.json` files. Some of `check`'s rules need only the file itself: `unknown-term`, `foreign-term` and `role-dangling`. These rules check term names only, so `"author": "Ada"` passes.

## Decision

Add a `lint` command that runs only the rules a `codemeta.json` can break on its own. It takes files, directories or a list of paths, and needs no source and no config. `check` and `lint` call the same function for these rules, so the two can't drift apart. `lint` doesn't go through `check()`, which requires a source.

`lint` runs in one process and imports only the standard library's `json` and the vendored data. It reports a file that isn't JSON as `invalid-json` and carries on. Its `jsonl` format prints one line per file as it goes, so memory stays flat over a large corpus. Parallel runs wait until a benchmark shows that one process misses the budget of 10,000 files in 3 s.

Type checks come from codemeta-drift's export, per [0002](0002-vendored-mapping.md): each term's range, the types each CodeMeta version defines, and their schema.org parents. Schema.org calls ranges guidelines and expects text anywhere, so a mismatch is split in two. A typed object outside the range is an error, `wrong-type`. A bare string where the range lists only classes is a warning, `text-not-object`. Users can ignore either one.

## Consequences

- The name is `lint`, not `validate`. In codemeta#368 people read "rejected" as "invalid", and `lint` says the file is checked against conventions, not that it fails a schema.
- `lint` ships first with the existing term rules. The type rules follow once codemeta-drift releases the ranges.
- A rule that needs another file, such as a version mismatch, stays in `check`.
