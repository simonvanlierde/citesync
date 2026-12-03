# citesync lint API

A Cloudflare Worker that runs [`citesync lint`](../docs/check.md#lint-many-files) over HTTP, so a catalogue can check citation and package metadata without installing anything. It serves `https://simonvanlierde.com/citesync/api/v1/`, next to the playground, and runs the citesync of the commit it was deployed from.

## Endpoints

| Request | Answer |
| --- | --- |
| `GET /citesync/api/v1/lint?url=<https URL>` | Fetches and lints the record. URL-encode the address. If its path has no supported filename, pass `&filename=<supported-file>` to select the format. Findings name the URL. |
| `POST /citesync/api/v1/lint` | Lints a UTF-8 body up to 100 kB. Pass `?filename=<supported-file>` to select the format. The filename defaults to `codemeta.json` and appears in findings. |
| `GET /citesync/api/v1/rules` | The rules, as `citesync rules --format json` prints them. |
| `GET /citesync/api/v1/` or `/openapi.json` | The OpenAPI 3.1 description. |

Both methods accept JSON, JSON-LD, YAML, TOML, XML and plain text. GET also accepts media types ending in `+json` or `+xml`, except XHTML. See the [OpenAPI description](https://simonvanlierde.com/citesync/api/v1/openapi.json) for the request types.

When GET has no filename override, it uses the filename in the URL if supported and falls back to CodeMeta otherwise.

A lint answers 200 with the report `citesync lint --format json` prints, even when it holds error findings. A record that can't be parsed as the selected format gives an `unreadable` finding. When no lint ran, the answer is an RFC 9457 `application/problem+json`:

| Status | When |
| ---: | --- |
| 400 | Missing `url` on GET, an invalid or repeated parameter, or an unknown parameter. Fetch requires HTTPS on port 443 and a public ASCII DNS hostname. It rejects user names, IP addresses, non-ASCII characters, backslashes, and the API's own address. |
| 405 | A method the path doesn't take. `Allow` lists the ones it does. |
| 413 | The POST body is larger than 100 kB. |
| 415 | The POST body has an unsupported media type or names a charset other than UTF-8. |
| 429 | Over 20 lint requests a minute from one IPv4 address or IPv6 /64. `Retry-After` says when to try again. |
| 500 | The lint failed. The answer holds no details, and nothing is logged. |
| 502 | The record URL failed, answered a non-2xx status, redirected more than 3 times or to a URL that may not be fetched, returned HTML or another unsupported media type, or exceeded 100 kB. |
| 504 | The record URL took longer than 10 seconds, redirects and body included. |

```sh
curl -sG https://simonvanlierde.com/citesync/api/v1/lint \
  --data-urlencode 'url=https://hssi.hsdcloud.org/api/view/software/geospacelab/?view=jsonld'
curl -s -H 'content-type: application/yaml' --data-binary @CITATION.cff \
  'https://simonvanlierde.com/citesync/api/v1/lint?filename=CITATION.cff'
```

The API accepts records up to 100 kB. Send a record you already have with POST to skip the upstream fetch. Use the CLI for larger records or batches. Record structure as well as size affects CPU time.

Lint reports use `Cache-Control: no-store`. The rules and OpenAPI description can be cached for one hour.
GET responses have an `ETag`. Send `If-None-Match` to get 304 when the response is unchanged.
For a lint request, the Worker still fetches the source before comparing the tag.

Any origin may call the API from a browser without credentials. The API exposes `ETag` and `Retry-After`,
and allows `Content-Type` and `If-None-Match` in preflight requests.
Workers invocation logs and traces are off.

## Run locally

Needs [uv](https://docs.astral.sh/uv/), Node and pnpm. From `api/`:

```sh
pnpm install --frozen-lockfile                  # Wrangler, pinned in package.json and pnpm-lock.yaml
uvx --from workers-py@1.17.9 pywrangler sync   # citesync from this checkout into python_modules/
pnpm exec wrangler dev                          # http://localhost:8787/citesync/api/v1/
```

Run `sync --force` after changing citesync source without changing the Worker lockfile. `pywrangler dev` does both steps, but with the latest Wrangler. The logic in `src/lint_api.py` is tested under CPython by `tests/test_api.py` (`just py-test tests/test_api.py`); `src/entry.py` holds the Workers runtime glue.

## Measure performance

From the repository root, `just bench-api` prints JSON Lines with warm CPU p50 and p95 and separately
measured peak Python allocations. Cases cover small, catalogue-shaped and dense CodeMeta, CFF
with 1, 20 and 100 authors, and a Python manifest. This runs the HTTP reply function in-process,
without measuring HTTP or the Worker runtime.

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

To deploy by hand, run `pnpm exec wrangler deploy` after `pywrangler sync`, with the same two values in the environment or after `wrangler login`.

The `global_fetch_strictly_public` compatibility flag sends a fetch to `simonvanlierde.com` through the public path, Workers included, not straight to the origin. The Worker also refuses record URLs on its own route and `workers.dev` host, so it can't call itself.

The Worker warms the common CodeMeta vocabularies, typo matcher and CFF reader in its deploy-time memory snapshot. The Free plan's 10 ms CPU limit is a useful performance target, not a guarantee for every accepted record.
