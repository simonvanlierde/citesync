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

## Hosted API cutover

No v1 route is approved for retirement. The existing Worker remains the live
implementation until a separate cutover. The [API guide](../api/README.md)
documents the current wire contract.

| Route | Consumer evidence | Cutover requirement |
| --- | --- | --- |
| `GET /lint`, `POST /lint` | Released `lint-url` clients use GET. The API guide shows both methods. | Keep URL and raw-body lint without changing response semantics. |
| `GET /source`, `POST /cite` | The Playground Fetch and public citation forms call these routes. The CLI uses the citation contract. | Keep both routes and test the shipped forms against them. |
| `POST /validate`, `GET /rules`, `GET /`, `GET /openapi.json` | The API guide documents batch validation and the rule catalog. The API root and OpenAPI describe the published routes. | Keep these operations and check the advertised schemas against actual replies. |
| `POST /generate`, `POST /export` | The API guide documents both and includes a direct example for generation. The Rust Playground generates and exports locally. | Keep both hosted routes until their wire behavior has a replacement or retirement is approved. |
| `POST /check`, `POST /config`, `POST /write`, `POST /init`, `POST /explain`, `POST /lookup` | The API guide and [live OpenAPI](https://simonvanlierde.com/citesync/api/v1/openapi.json) publish these routes. External usage is unknown. | Keep all six hosted routes. The preview planner's explicit ownership rules do not replace the legacy v1 repository contract. |

The [Rust Worker candidate](../api/rust/README.md) tests its supported
operations with mocked upstreams in workerd. It does not advertise the
eight remaining operations. The existing Worker still answers them. Its lint
and validation also accept named inputs such as `DESCRIPTION`, `pom.xml`,
`_extension.yml` and `Project.toml`, which the candidate does not parse.
A route can still have external consumers when nothing in this
repository calls it. If route-level aggregates become available, use counts by
operation only. Do not collect URLs or query strings.

Run the public wire checks with synthetic file bodies and a pinned public
CFF. They exercise the existing service and check the published route list.

```sh
node --test api/public-wire.test.mjs
```

Set `CITESYNC_WIRE_API` to an approved preview's v1 base URL to check the
same contract. This command is expected to fail on a candidate that omits
published operations.

## Release and rollback gates

Keep the CLI, Pages, and Worker release decisions separate. The draft
builds candidates but does not deploy them. The existing production
workflows still deploy on main. Check their triggers before merging or
changing any production routing.

1. **CLI.** Run the [native distribution matrix](../packaging/native/README.md)
   on the release commit. Check the Cargo version and the hashes of the
   unpacked archive, wheel and installed binary on each target. Keep the
   [0.10.0 release](https://github.com/simonvanlierde/citesync/releases/tag/v0.10.0)
   and its hook revision available. To roll back, reinstall that exact
   version and restore the old hook revision and project configuration.
   Do not assume a pre-release binary can read the previous configuration.
   Publishing and tagging require a separate release decision.
2. **Pages.** Build with `just playground-build`, then `just docs`. Check
   Fetch and Cite against the existing Worker before switching any
   traffic. Follow the [Playground preview procedure](../playground/README.md#publish).
   Save the previous successful `github-pages` artifact and its
   commit and deployment ID. For this rehearsal the artifact was from
   [run 47211838726](https://github.com/simonvanlierde/citesync/actions/runs/47211838726)
   at `68d2b9d`. Copy the old content-hashed asset directories into the
   candidate before deployment. For rollback, start with the saved site
   and retain the candidate's hashed directories so tabs opened during
   the rollout continue to load. Recheck docs URLs, anchors, CSP and the
   two hosted forms. Do not roll back the Worker for a Pages-only fault.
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
   headroom. Once parity and plan measurements pass, schedule the
   production switch as its own change. To roll back, restore the pinned
   [Worker version](https://developers.cloudflare.com/workers/versions-and-deployments/rollbacks/)
   and recheck v1, without rebuilding or reverting Pages.

Do not remove the Python runtime or packaging while a retained operation
still depends on it. Keep Zensical as a separate docs-build dependency.
