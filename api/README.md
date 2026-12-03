# citesync API

The Cloudflare Worker at `https://simonvanlierde.com/citesync/api/v1/` runs the same Python engine as the CLI and Playground. See [what runs where](../docs/parity.md) for workflow equivalents.

## Endpoints

Paths are relative to `/citesync/api/v1/`. The [OpenAPI description](https://simonvanlierde.com/citesync/api/v1/openapi.json) defines the request and response fields.

| Request | Input and result |
| --- | --- |
| `POST /generate` | A `filename` and `text`, or `details` with a title and authors. Returns files, templates, review, notes and findings. Set `archive` for a base64 ZIP. |
| `POST /validate` | A `files` map of names to UTF-8 text. Returns a JSON lint report, or choose `format: "jsonl"` for a `jsonl` string or `format: "sarif"` for a SARIF object. |
| `GET /lint?url=…` | Fetches and lints a public HTTPS record. URL-encode the URL. Uses the filename in the URL or defaults to CodeMeta. An optional `filename` overrides that choice. Findings name the URL. |
| `POST /lint` | Lints a UTF-8 metadata body, defaulting to CodeMeta. Pass `?filename=` to select another format and name it in findings. |
| `GET /source?url=…` | Returns the public record as UTF-8 text with a supported filename hint, or null if none is known. The playground checks the returned file locally. |
| `POST /check`, `/config` | Supply repository files. Returns the findings report or effective configuration. |
| `POST /write`, `/init` | Supply repository files. Returns the changed files, a unified diff and a report. Does not change a checkout. |
| `POST /export` | Supply repository files and a `format`. Returns citation `text` and `notes`. |
| `POST /cite` | An `identifier` and optional `format`, `preferred`, `openalex`, `capture` or `replay`. Returns the citation and provenance. |
| `GET /rules`, `POST /explain` | List rules or explain a single rule ID (`{"rule":"name-mismatch"}`). |
| `POST /lookup` | Search terms and paths with a `query`. Returns matching fields and the mapping pin. |
| `GET /`, `GET /openapi.json` | Read the OpenAPI 3.1 description. |

The source route uses the same URL, file-size and rate limits as lint. Its response is not cached.

Both `/lint` methods accept JSON, JSON-LD, YAML, TOML, XML and plain text.
GET also accepts media types ending in `+json` or `+xml`, except XHTML.
`application/octet-stream` is accepted when the filename is supplied or inferred from the URL.

Except for raw `/lint`, send JSON POST bodies with `Content-Type: application/json`. Use a file map such as `{"files":{"CITATION.cff":"…","src/package.json":"…"}}` for repository operations. Supply `tags` for version checks. Validation and repository requests accept at most 64 supplied files. Each configured file, manifest, export, required-field or fill-missing collection may name up to 50 paths. Repository results are limited to 1 MB. `source`, `dataset_codemeta` and `dataset_license` can override config values. Add `report_format: "sarif"` to check or write for an accompanying SARIF report. For a private repository, fetch the files with your normal authenticated client and supply only the required content. The API does not accept or use repository credentials.

```sh
curl -sG https://simonvanlierde.com/citesync/api/v1/lint \
  --data-urlencode 'url=https://hssi.hsdcloud.org/api/view/software/geospacelab/?view=jsonld'
curl -s -H 'content-type: application/json' --data-binary @codemeta.json \
  https://simonvanlierde.com/citesync/api/v1/lint
curl -s -H 'content-type: application/yaml' --data-binary @CITATION.cff \
  'https://simonvanlierde.com/citesync/api/v1/lint?filename=CITATION.cff'
curl -s -H 'content-type: application/json' \
  --data-binary '{"details":{"title":"radiumatlas","authors":[{"given":"Marie","family":"Skłodowska-Curie"}]}}' \
  https://simonvanlierde.com/citesync/api/v1/generate
```

A successful operation returns 200 even if its findings include errors. HTTP request or operation failures use `application/problem+json`.

Lint uses LibYAML for simple block-style CFF and ruamel.yaml for other CFF, including parse errors.

| Status | When |
| ---: | --- |
| 400 | A request is malformed or an operation cannot use its inputs. URL lint requires one HTTPS URL on a public DNS host with the default port and no credentials. |
| 405 | The method is unsupported. `Allow` lists supported methods. |
| 413 | A body exceeds 100 kB, 2 MB for generate or 6 MB for cite. The generation input file itself may be up to 1 MB. |
| 415 | The body has an unsupported media type or charset. Use UTF-8. |
| 429 | Over 20 operations a minute from one IPv4 address or IPv6 /64. `Retry-After` says when to retry. |
| 500 | The operation failed unexpectedly. The answer does not contain a traceback. |
| 502 | Lint could not use the fetched record, or a citation provider failed, rate-limited the service, or returned too much data. |
| 504 | The lint fetch or citation lookup exceeded its 10-second network deadline. |

Online citation fetches use the existing public providers only, with no redirects. The Worker reads up to 4 MB of provider responses in a request. To replay a citation, submit the returned `capture` object as `replay` with the original identifier. Replay checks the mapping and response hashes. Cite returns the same versioned report as `citesync cite --json`. The [citation guide](../docs/cite.md) describes the equivalent CLI commands.

Operations use `Cache-Control: no-store`. The rules and OpenAPI can be cached for one hour. Send `If-None-Match` with a GET to receive 304 if the `ETag` is unchanged. For URL lint, the Worker still fetches the source before comparing the tag. Any origin can call the API without credentials and read `ETag` and `Retry-After`. Invocation logs and traces are off.

## Run locally

Needs [uv](https://docs.astral.sh/uv/), Node and pnpm. From `api/`:

```sh
pnpm install --frozen-lockfile                  # Wrangler, pinned in package.json and pnpm-lock.yaml
uvx --from workers-py@1.17.9 pywrangler sync   # citesync from this checkout into python_modules/
pnpm exec wrangler dev                          # http://localhost:8787/citesync/api/v1/
```

To exercise the private Wasm binding, build the compute module from the repository root, then start both Workers locally:

```sh
just wasm-writer-build
uv run api/build_compute.py experiments/rust-lint/target/writer-wasm
cd api
pnpm exec wrangler dev -c wrangler.rust.json -c wrangler.compute.jsonc
```

The Python Worker still owns HTTP validation, rate limiting, remote fetches, and response bytes. The private Worker tries compatible POST lint, JSON and JSONL batch validation, and generation without an archive. Declined or invalid replies go back to Python.

Run `sync --force` after changing citesync source without changing the Worker lockfile. `pywrangler dev` does both steps, but with the latest Wrangler. Routing in `src/lint_api.py` is tested under CPython (`just py-test tests/test_api.py`). `src/entry.py` adapts Workers requests, streams and fetch. Try the examples above with `http://localhost:8787` before deploying.

## Measure performance

From the repository root, `just bench-api` reports warm CPU p50 and p95 and peak Python allocations as JSON Lines. It runs the full HTTP router in-process without network calls. Cases include CodeMeta, CFF with 1, 20 and 100 authors, a Python manifest, dense repository inputs and a large citation replay. Use `--cold` to measure the first request after Worker warmup in a fresh interpreter. With no case selected, `just profile-api` writes `profile/api.html`.

Run `just bench-api cff-100` to time one case. Run `just profile-api cff-100` to write
`profile/api-cff-100.html`. The profiler samples lint after warmup and does not trace allocations.
The [contributor guide](../.github/CONTRIBUTING.md#profile) describes CI artifacts
and how to compare revisions.

To replay the same CFF record against a local Worker, start Wrangler as described above, then
run these commands from the repository root. Replace the base URL with a Worker Preview URL to
measure Worker CPU in the profiler. Local HTTP elapsed time includes request handling and
does not measure Worker CPU.

```sh
just bench-api-body cff-100 | curl --fail-with-body -sS \
  -H 'content-type: application/yaml' --data-binary @- \
  'http://localhost:8787/citesync/api/v1/lint?filename=CITATION.cff'
```

For a deployed Worker, read `workersInvocationsAdaptive` for script `citesync-api` in [Cloudflare Analytics](https://developers.cloudflare.com/analytics/graphql-api/tutorials/querying-workers-metrics/). Record invocation count, CPU p50 and p95, startup CPU, and errors separately from wall time. Use [Worker Preview profiling](https://developers.cloudflare.com/changelog/post/2026-11-23-previews-profiling/) for runtime comparisons, with POST first to exclude upstream latency and GET as a separate check. Use the same records and compare findings and response status before comparing speed.

## Deploy

The [api workflow](../.github/workflows/api.yml) deploys on every push to `main` that changes `api/` or `src/`, after the whole Python test suite passes. It installs Wrangler from `pnpm-lock.yaml` before any secret is in the environment. It needs two secrets in the `cloudflare` environment, with the environment's deployment branches limited to `main`:

- `CLOUDFLARE_ACCOUNT_ID`: the account that holds the `simonvanlierde.com` zone.
- `CLOUDFLARE_API_TOKEN`: a custom token with **Account › Workers Scripts › Edit** on that account, and **Zone › Workers Routes › Edit** and **Zone › Zone › Read** on `simonvanlierde.com`, and nothing else. Wrangler looks up the route's `zone_name` with the List Zones API, which needs Zone Read.

Set the repository variable `CITESYNC_RUST_CUTOVER=1` for the coordinated cutover. The workflow tests the Wasm backend and deploys the private Worker before adding its binding to the public API. The compute Worker has no public route or preview URL. Clear the variable and rerun the workflow from `main` to deploy the same API without its binding.

To deploy by hand, run `pnpm exec wrangler deploy` after `pywrangler sync`, with the same two values in the environment or after `wrangler login`.

The `global_fetch_strictly_public` compatibility flag sends a fetch to `simonvanlierde.com` through the public path, Workers included, not straight to the origin. The Worker also refuses record URLs on its own route and `workers.dev` host, so it can't call itself.

The deploy-time Worker snapshot warms the lint vocabularies, the CFF reader, operation imports, mapping and static descriptions. Local benchmarks measure CPython, not the deployed Worker. Profile a Worker preview before deploying generation to a plan with a 10 ms per-request CPU limit. See [Workers CPU limits](https://developers.cloudflare.com/workers/platform/limits/#cpu-time).
