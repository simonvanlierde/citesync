# citesync lint API

A Cloudflare Worker that runs [`citesync lint`](../docs/check.md#lint-many-files) over HTTP, so a catalogue can check a CodeMeta JSON-LD record without installing anything. It serves `https://simonvanlierde.com/citesync/api/v1/`, next to the playground, and runs the citesync of the commit it was deployed from.

## Endpoints

| Request | Answer |
| --- | --- |
| `GET /citesync/api/v1/lint?url=<https URL>` | Fetches the record and lints it. URL-encode the record URL: no other query parameter is allowed. Findings name the URL as their `file`. |
| `POST /citesync/api/v1/lint` | Lints the body: UTF-8 `application/json` or `application/ld+json`, at most 100 kB. Findings name `codemeta.json`. |
| `GET /citesync/api/v1/rules` | The rules, as `citesync rules --format json` prints them. |
| `GET /citesync/api/v1/` or `/openapi.json` | The OpenAPI 3.1 description. |

A lint answers 200 with the report `citesync lint --format json` prints, even when it holds error findings. A record that isn't JSON gives an `unreadable` finding. When no lint ran, the answer is an RFC 9457 `application/problem+json`:

| Status | When |
| ---: | --- |
| 400 | No `url`, more than one, another query parameter, or a URL that may not be fetched: not https, a port other than 443, a user name, an IP address, a local host name, a host that isn't a plain ASCII DNS name, non-ASCII characters or a backslash anywhere, or this API itself. |
| 405 | A method the path doesn't take. `Allow` lists the ones it does. |
| 413 | The POST body is larger than 100 kB. |
| 415 | The POST body is not `application/json` or `application/ld+json`, or names a charset other than UTF-8. |
| 429 | Over 20 lint requests a minute from one IPv4 address or IPv6 /64. `Retry-After` says when to try again. |
| 500 | The lint failed. The answer holds no details, and nothing is logged. |
| 502 | The record URL failed, answered a non-2xx status, redirected more than 3 times or to a URL that may not be fetched, returned HTML or another non-JSON type, or exceeded 100 kB. |
| 504 | The record URL took longer than 10 seconds, redirects and body included. |

```sh
curl -sG https://simonvanlierde.com/citesync/api/v1/lint \
  --data-urlencode 'url=https://hssi.hsdcloud.org/api/view/software/geospacelab/?view=jsonld'
curl -s -H 'content-type: application/json' --data-binary @codemeta.json \
  https://simonvanlierde.com/citesync/api/v1/lint
```

Records are limited to 100 kB because the Workers Free plan gives a request 10 ms of CPU, and a lint costs about 0.06 ms a kB under CPython and more under Pyodide. Lint larger records with the CLI.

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

Run `sync` again after changing citesync. `pywrangler dev` does both steps, but with the latest Wrangler. The logic in `src/lint_api.py` is tested under CPython by `tests/test_api.py` (`just py-test tests/test_api.py`); `src/entry.py` holds the Workers runtime glue.

## Deploy

The [api workflow](../.github/workflows/api.yml) deploys on every push to `main` that changes `api/` or `src/`, after the whole Python test suite passes. It installs Wrangler from `pnpm-lock.yaml` before any secret is in the environment. It needs two secrets in the `cloudflare` environment, with the environment's deployment branches limited to `main`:

- `CLOUDFLARE_ACCOUNT_ID`: the account that holds the `simonvanlierde.com` zone.
- `CLOUDFLARE_API_TOKEN`: a custom token with **Account › Workers Scripts › Edit** on that account, and **Zone › Workers Routes › Edit** and **Zone › Zone › Read** on `simonvanlierde.com`, and nothing else. Wrangler looks up the route's `zone_name` with the List Zones API, which needs Zone Read.

To deploy by hand, run `pnpm exec wrangler deploy` after `pywrangler sync`, with the same two values in the environment or after `wrangler login`.

The `global_fetch_strictly_public` compatibility flag sends a fetch to `simonvanlierde.com` through the public path, Workers included, not straight to the origin. The Worker also refuses record URLs on its own route and `workers.dev` host, so it can't call itself.

The Worker runs on the Workers Free plan: 10 ms of CPU a request and 100,000 requests a day. Module-level code, including a first lint, runs at deploy time and is kept in the memory snapshot, so a request pays only for its own lint.
