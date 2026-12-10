# citesync API

The Cloudflare Worker at `https://simonvanlierde.com/citesync/api/v1/` runs the Rust engine that the CLI and Playground use, compiled to WebAssembly. Its source is in [`rust/`](rust/README.md). See [what runs where](../docs/parity.md) for workflow equivalents.

## Endpoints

Paths are relative to `/citesync/api/v1/`. The [OpenAPI description](https://simonvanlierde.com/citesync/api/v1/openapi.json) defines the request and response fields.

| Request | Input and result |
| --- | --- |
| `POST /validate` | A `files` map of names to UTF-8 text. Returns a JSON lint report, or choose `format: "jsonl"` for a `jsonl` string or `format: "sarif"` for a SARIF object. |
| `GET /lint?url=…` | Fetches and lints a public HTTPS record. URL-encode the URL. Uses the filename in the URL or defaults to CodeMeta. An optional `filename` overrides that choice. Findings name the URL. `citesync lint-url` calls this. |
| `POST /lint` | Lints a UTF-8 metadata body, defaulting to CodeMeta. Pass `?filename=` to select another format and name it in findings. |
| `GET /source?url=…` | Returns the public record as UTF-8 text with a supported filename hint, or null if none is known. The Playground's Fetch checks the returned file locally. |
| `POST /cite` | An `identifier` and optional `format`, `preferred`, `openalex`, `capture` or `replay`. Returns the citation and provenance. `citesync cite` and the Playground's Cite call this. |
| `GET /rules` | List the lint rules. |
| `GET /`, `GET /openapi.json` | Read the OpenAPI 3.1 description. |

Generate and export run locally in the CLI and Playground, with no API call.

The source route uses the same URL, file-size and rate limits as lint. Its response is not cached.

Both `/lint` methods accept JSON, JSON-LD, YAML, TOML, XML and plain text.
GET also accepts media types ending in `+json` or `+xml`, except XHTML.
`application/octet-stream` is accepted when the filename is supplied or inferred from the URL.

Except for raw `/lint`, send JSON POST bodies with `Content-Type: application/json`. Validation accepts at most 64 files.

```sh
curl -sG https://simonvanlierde.com/citesync/api/v1/lint \
  --data-urlencode 'url=https://hssi.hsdcloud.org/api/view/software/geospacelab/?view=jsonld'
curl -s -H 'content-type: application/yaml' --data-binary @CITATION.cff \
  'https://simonvanlierde.com/citesync/api/v1/lint?filename=CITATION.cff'
curl -s -H 'content-type: application/json' --data '{"identifier":"10.7717/peerj-cs.86"}' \
  https://simonvanlierde.com/citesync/api/v1/cite
```

A successful operation returns 200 even if its findings include errors. HTTP request or operation failures use `application/problem+json`.

| Status | When |
| ---: | --- |
| 400 | A request is malformed or an operation cannot use its inputs. URL lint requires one HTTPS URL on a public DNS host with the default port and no credentials. |
| 404 | The path is not one of the endpoints above. |
| 405 | The method is unsupported. `Allow` lists supported methods. |
| 413 | A body exceeds 100 kB, or 6 MB for cite. |
| 415 | The body has an unsupported media type or charset. Use UTF-8. |
| 429 | Over 20 operations a minute from one IPv4 address or IPv6 /64. `Retry-After` says when to retry. |
| 500 | The operation failed unexpectedly. |
| 502 | Lint could not use the fetched record, or a citation provider failed, rate-limited the service, or returned too much data. |
| 504 | The lint fetch or citation lookup exceeded its 10-second network deadline. |

Online citation fetches use the existing public providers only, with no redirects. The Worker reads up to 4 MB of provider responses in a request. GitHub limits unauthenticated calls per address, and Cloudflare shares its outgoing addresses, so a GitHub citation can fail with 502 and work on a retry. To replay a citation, submit the returned `capture` object as `replay` with the original identifier. Replay checks the mapping and response hashes. Cite returns the same versioned report as `citesync cite --json`. The [citation guide](../docs/cite.md) describes the equivalent CLI commands.

Operations use `Cache-Control: no-store`. The rules and OpenAPI can be cached for one hour. Send `If-None-Match` with a GET to receive 304 if the `ETag` is unchanged. For URL lint, the Worker still fetches the source before comparing the tag. Any origin can call the API without credentials and read `ETag` and `Retry-After`. Invocation logs and traces are off.

## Run and test locally

[`rust/README.md`](rust/README.md) lists the toolchain and the build and test commands. To serve the Worker on `http://localhost:8787/citesync/api/v1/`, run `pnpm exec wrangler dev -c rust/wrangler.jsonc` from `api/` after the build. Run `node --test api/public-wire.test.mjs` from the repository root to check the deployed API, or set `CITESYNC_WIRE_API` to another v1 base URL.

## Measure performance

Run `pnpm exec wrangler tail preflight-citesync-api --format json` and send the cases to the preflight Worker's ordinary `workers.dev` URL. Cloudflare does not expose logs for version-specific URLs. Each event records `cpuTime` and `wallTime` in milliseconds. Keep under the rate limit, and record CPU percentiles and errors separately from wall time. The account is on the Workers Free plan, with a 10 ms CPU budget per request and some burst flexibility. In rehearsal, lint of a 55 kB CFF with 400 authors took 25 ms at p50 and 40 ms at p90. The other routes took at most 2 ms at p90. A local workerd run does not measure plan CPU.

## Deploy

The [api workflow](../.github/workflows/api.yml) runs after a relevant push to `main` or a manual dispatch from `main`. It builds the Worker once and runs the local wire tests. It deploys to a separate preflight Worker in the same account, with no production routes. The account needs a registered `workers.dev` subdomain. The workflow tests the candidate's version-specific URL before deploying the same build to production.

The release checks add a live Crossref test DOI, replay of the captured response, and three lint requests with a 400-author CFF. A failed preflight leaves production untouched. After switching, the workflow confirms that the new production version serves all traffic. It then repeats the release checks against the production route.

The workflow installs Wrangler from `pnpm-lock.yaml` before any secret is in the environment. It needs two secrets in the `cloudflare` environment, with deployment branches limited to `main`:

- `CLOUDFLARE_ACCOUNT_ID`: the account that holds the `simonvanlierde.com` zone.
- `CLOUDFLARE_API_TOKEN`: a custom token with **Account › Workers Scripts › Edit** on that account, and **Zone › Workers Routes › Edit** and **Zone › Zone › Read** on `simonvanlierde.com`, and nothing else. Wrangler looks up the route's `zone_name` with the List Zones API, which needs Zone Read.

### GitHub token for citation lookup

Without a token, GitHub allows 60 API requests an hour from the Worker's shared addresses, so hosted cite of a GitHub repository can fail with HTTP 403. The Worker reads an optional `GITHUB_TOKEN` secret and sends it as a bearer token on its `api.github.com` requests only. It does not send it to `raw.githubusercontent.com`, does not follow redirects, and does not log or return it. Use a fine-grained token with read access to public repositories only: a token that can read private repositories would let any caller cite one, and get its CITATION.cff back. Environments don't inherit secrets, so set it on the production Worker and on the preflight Worker, from `api/`:

```sh
pnpm exec wrangler secret put GITHUB_TOKEN -c rust/wrangler.jsonc
pnpm exec wrangler secret put GITHUB_TOKEN -c rust/wrangler.jsonc --env preflight
```

A secret persists across deploys. Remove it with `pnpm exec wrangler secret delete GITHUB_TOKEN -c rust/wrangler.jsonc`, adding `--env preflight` for the preflight Worker.

### Restore the previous version

Before switching, the workflow saves the active production version and its restore command in the run summary. If the deploy, version check or smoke test fails, check the active deployment before retrying. Restore the recorded version for a Worker regression or repeated CPU-limit errors. A provider outage alone does not call for a rollback.

Run the recorded command from `api/`, with the same credentials or after `wrangler login`:

```sh
pnpm exec wrangler rollback <version-id> --name citesync-api
```

Check the active version with `pnpm exec wrangler deployments status --name citesync-api`. Rerun the public wire checks from the repository root. Do not rebuild or revert Pages for a Worker-only rollback.

The `global_fetch_strictly_public` compatibility flag sends a fetch to `simonvanlierde.com` through the public path, Workers included, not straight to the origin. The Worker also refuses record URLs on its own route and `workers.dev` host, so it can't call itself.
