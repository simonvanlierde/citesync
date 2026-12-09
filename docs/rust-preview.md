# Native runtime switch

These maintainer notes cover moving the hosted API and the site to the Rust
build, and how to roll back each part. To use the CLI, start with
[Getting started](getting-started.md) and the [configuration guide](config.md).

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

Keep the CLI, Pages and Worker release decisions separate. Merge the Python
runtime removal only after the Worker and Pages switches and their rollback
window.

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
3. **Worker.** The hosted preview passed the public wire checks, live
   Fetch and Cite, and the CLI's hosted commands. On the Workers Free plan
   its CPU was at most 2 ms at p90 on every route except lint of a 55 kB,
   400-author CFF (25 ms p50, 40 ms p90), where the Python Worker took 56 ms
   and 74 ms. The switch change deploys the Rust build to
   `citesync-api` through the api workflow. Before merging, record the
   active version with `wrangler deployments status --name citesync-api`.
   To roll back, run `wrangler rollback <that version> --name citesync-api`
   and recheck v1, without rebuilding or reverting Pages. A rollback
   between the Python and Rust builds was rehearsed on the preview Worker
   in both directions.

The [v0.10.0 tag](https://github.com/simonvanlierde/citesync/tree/v0.10.0) retains the
old Python source and release build. Zensical remains a separate docs dependency.
