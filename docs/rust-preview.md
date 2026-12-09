# Rust integration preview

This branch builds a native CLI and a Wasm module from the same Rust planner.
The existing Python release and hosted API are separate from this preview.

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
export run locally in the Rust Playground and CLI. The existing Worker
continues to answer its current routes until the production switch.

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

Keep the CLI, Pages, and Worker release decisions separate. Merging deploys
only the existing Python Worker, unchanged in behaviour but with a new
version ID. Record that ID after the merge for Worker rollback.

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
   forms. The site live before the switch, built at `68d2b9d`, is kept
   until 2027-03-04 as the artifact of
   [run 47236438260](https://github.com/simonvanlierde/citesync/actions/runs/47236438260).
   To roll back, rerun the workflow with `rollback_run` set to that run ID. Do not roll back the Worker for a
   Pages-only fault.
3. **Worker.** Keep the existing deployment and record its active Worker
   version ID before any traffic change. The last production deploy at this
   rehearsal was [run 47207941808](https://github.com/simonvanlierde/citesync/actions/runs/47207941808),
   Worker version `dee2f591-2e55-49ae-a408-7d1d937cd7af`. Recheck that ID at cutover.
   Use a separate approved preview
   with the same plan and compatibility flags, without a production
   route. Run the public wire checks against it. Compare raw CodeMeta,
   small and large CFF, a mixed validation batch, and citation replay
   before adding live-provider cases. Compare findings and headers first.
   Record CPU percentiles, errors, and cold-start behavior separately
   from wall time. Use [Worker Preview profiling](https://developers.cloudflare.com/changelog/post/2026-11-23-previews-profiling/)
   to investigate CPU. A local workerd run does not establish plan
   headroom. Once the supported workflows and plan measurements pass, schedule the
   production switch as its own change. To roll back, restore the pinned
   [Worker version](https://developers.cloudflare.com/workers/versions-and-deployments/rollbacks/)
   and recheck v1, without rebuilding or reverting Pages.

Remove the Python Worker after the switch once the rollback window closes.
Keep Zensical as a separate docs-build dependency.
