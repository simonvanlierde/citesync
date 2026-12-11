# Rust integration preview

The native CLI, Wasm Playground and Rust Worker share the Rust planner.
The last Python release remains available from its tag.

```toml
source = "CITATION.cff"

[managed]
"codemeta.json" = "codemeta-3.0"
```

Only files listed in `[managed]` can be regenerated. Adopting a file discards
anything the renderer cannot derive from the authority. The preview supports
CodeMeta, CFF, Zenodo, BibTeX, and RIS as managed outputs. Manifests stay
read-only. Old `files`, `exports`, and `write-manifests` settings do not grant
ownership. Replace them with explicit paths, then run `write --dry-run` before
applying your first write. Create the parent directories for managed files
before previewing or applying a write.

A .zenodo.json from export, generate or a managed write gives each
contributor the type `Other`, which Zenodo requires, as DataCite XML does.
citesync does not derive a Zenodo type from contribution roles.

```sh
cargo build --locked --bin citesync
target/debug/citesync write --root path/to/project --dry-run
target/debug/citesync write --root path/to/project
```

The preview CLI also offers `lint`, `lint-url`, `rules`, `generate`,
`export` and `cite`. Online citation and URL lint use the existing hosted
API without following redirects. Replay reads a saved API, Playground or CLI
capture and needs no network. The report keeps the captured response rows
and uses the native mapping label for the verified mapping bytes. See the
[citation guide](cite.md#replay-a-citation-offline) and the
[native install proof](../packaging/native/README.md). The browser build
uses the matching `wasm-bindgen` CLI.

```sh
pnpm install --frozen-lockfile
just playground-build
pnpm run test:browser:rust
```

The app build does not use Python. Run `just docs` separately to add the
Zensical documentation.

## Authority and exit status

Without a configured source, `check` selects an authority only when the
supplied files contain a single eligible candidate. Use `--source` to select
one explicitly. The native CLI checks conventional metadata paths at the
project root. For a nested authority, name its project-relative path in
`citesync.toml` or with `--source`.

Check skips manifests of packages nobody installs: a private package.json,
a pyproject.toml without `[build-system]` or `[project]`, and a virtual
Cargo workspace. It neither compares them nor picks one as the authority,
unless you name it as the source.

Cargo inheritance reads workspace metadata without making the workspace
manifest a target. A dynamic PEP 621 field stays absent. A CodeMeta 4.0
output needs the `codemeta-4.0` renderer or an explicit `--migrate-codemeta`
to replace it with 3.0.

| Status | Meaning |
| --- | --- |
| 0 | No findings |
| 1 | Findings remain after the command. Managed writes may have succeeded. |
| 2 | Invalid command-line arguments |
| 3 | Operation failed. A write reports which files landed and which did not. |

Each file replacement is separate. If a replacement fails after another
file landed, the CLI does not roll back the file it already wrote.

Use a filesystem that supports hard links. Close editors that write in place
before running `write`. During a replacement, the old file moves out of the
way before the new file appears. If the command is interrupted or cannot
restore the old file, look for a `.citesync-write-*` directory beside the
output. Its `destination` file names the original path. Recover the file
named `previous` without overwriting any newer file at that path.

## Hosted API cutover

The Rust Worker serves the routes used by the Playground and CLI. Keep
`GET /source` and `POST /cite` for Fetch and Cite, and `GET /lint` for
`lint-url`. The Worker also supports raw lint, batch validation, rules,
and OpenAPI. Its OpenAPI document lists the supported endpoints.

The switch does not require ports of the Python-only endpoints
(`/check`, `/config`, `/explain`, `/export`, `/generate`, `/init`,
`/lookup`, and `/write`) or exact legacy format parity. Generate and
export run locally in the Rust Playground and CLI. The removed routes
answer 404.

Run the public smoke tests with synthetic citation data and a pinned
public CFF:

```sh
node --test api/public-wire.test.mjs
```

Set `CITESYNC_WIRE_API` to the preview's v1 base URL to check the same
supported surface before switching. The
[Rust Worker tests](../api/rust/README.md) exercise provider behavior with
mocked upstreams.

## Release and rollback gates

Keep the CLI, Pages and Worker release decisions separate. The Worker
switch does not publish the CLI or deploy Pages. Merge the Python runtime
removal only after the Worker and Pages switches and their rollback window.

1. **CLI.** Run the [native distribution matrix](../packaging/native/README.md)
   on the release commit. Check the Cargo version and the hashes of the
   unpacked archive, wheel and installed binary on each target. Keep the
   [0.10.0 release](https://github.com/simonvanlierde/citesync/releases/tag/v0.10.0)
   and its hook revision available. To roll back, reinstall that exact
   version and restore the old hook revision and project configuration.
   Do not assume a pre-release binary can read the previous configuration.
   Publishing and tagging require a separate release decision.
2. **Pages.** Merging does not deploy the site. Follow the
   [Playground publish procedure](../playground/README.md#publish): record
   the run ID of the last Pages deployment, run the Pages workflow by hand
   on `main`, then recheck docs URLs, anchors, CSP and the two hosted
   forms. After the Worker switch, check that the published
   [parity guide](parity.md) links to the current HTTP API reference.
   The site live before the switch, built at `68d2b9d`, is kept
   until 2027-03-04 as the artifact of
   [run 47236438260](https://github.com/simonvanlierde/citesync/actions/runs/47236438260).
   To roll back, rerun the workflow with `rollback_run` set to that run ID. Do not roll back the Worker for a
   Pages-only fault.
3. **Worker.** The [API deploy workflow](../api/README.md#deploy) checks
   the exact candidate before switching traffic. The large CFF rehearsals
   exceeded the Free plan's nominal CPU budget. The three large CFF
   requests are a release gate, not a capacity measurement. If the gate
   fails, leave production unchanged and check the preview's CPU percentiles
   and quota errors before deciding which input sizes or plan to support.
   Compare GitHub rate-limit failures separately from Worker errors.
   For a production regression, use the
   [recorded restore command](../api/README.md#restore-the-previous-version).
   A rollback between the Python and Rust builds was rehearsed on the
   preview Worker in both directions.

The [v0.10.0 tag](https://github.com/simonvanlierde/citesync/tree/v0.10.0) retains the
old Python source and release build. Zensical remains a separate docs dependency.
