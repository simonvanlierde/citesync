# citesync lint API

A Cloudflare Worker that runs [`citesync lint`](../docs/check.md#lint-many-files) over HTTP, so a catalogue can check a CodeMeta JSON-LD record without installing anything. It serves `https://simonvanlierde.com/citesync/api/v1/`, next to the playground, and runs the citesync of the commit it was deployed from.

## Endpoints

| Request | Answer |
| --- | --- |
| `GET /citesync/api/v1/lint?url=<https URL>` | Fetches the record and lints it. Findings name the URL as their `file`. |
| `POST /citesync/api/v1/lint` | Lints the body: `application/json` or `application/ld+json`, at most 1 MB. Findings name `codemeta.json`. |
| `GET /citesync/api/v1/rules` | The rules, as `citesync rules --format json` prints them. |
| `GET /citesync/api/v1/` or `/openapi.json` | The OpenAPI 3.1 description. |

A lint answers 200 with the report `citesync lint --format json` prints, even when it holds error findings. A record that isn't JSON gives an `unreadable` finding. When no lint ran, the answer is an RFC 9457 `application/problem+json`:

| Status | When |
| ---: | --- |
| 400 | No `url`, more than one, or one that may not be fetched: not https, a port other than 443, a user name, an IP address, or a local host name. |
| 413 | The POST body is larger than 1 MB. |
| 415 | The POST body is not `application/json` or `application/ld+json`. |
| 429 | Over 20 lint requests a minute from one IP address. `Retry-After` says when to try again. |
| 502 | The record URL failed, answered a non-2xx status, redirected more than 3 times or to a URL that may not be fetched, returned HTML or another non-JSON type, or exceeded 1 MB. |
| 504 | The record URL took longer than 10 seconds, redirects and body included. |

```sh
curl -sG https://simonvanlierde.com/citesync/api/v1/lint \
  --data-urlencode 'url=https://hssi.hsdcloud.org/api/view/software/geospacelab/?view=jsonld'
curl -s -H 'content-type: application/json' --data-binary @codemeta.json \
  https://simonvanlierde.com/citesync/api/v1/lint
```

A GET lint is cached at the edge for 5 minutes per URL and deploy (Workers Cache), with an `ETag`. The Worker doesn't log request URLs or bodies: Workers invocation logs and traces are off.

## Run locally

Needs [uv](https://docs.astral.sh/uv/) and Node. From `api/`:

```sh
uvx --from workers-py@1.17.9 pywrangler sync   # citesync from this checkout into python_modules/
npx --yes wrangler@4.164.0 dev                  # http://localhost:8787/citesync/api/v1/
```

Run `sync` again after changing citesync. `pywrangler dev` does both steps, but with the latest Wrangler. The logic in `src/lint_api.py` is tested under CPython by `tests/test_api.py` (`just py-test tests/test_api.py`); `src/entry.py` holds the Workers runtime glue.

## Deploy

The [api workflow](../.github/workflows/api.yml) deploys on every push to `main` that changes `api/` or `src/`. It needs two repository secrets:

- `CLOUDFLARE_ACCOUNT_ID`: the account that holds the `simonvanlierde.com` zone.
- `CLOUDFLARE_API_TOKEN`: a custom token with **Account › Workers Scripts › Edit** on that account and **Zone › Workers Routes › Edit** on `simonvanlierde.com`, and nothing else.

To deploy by hand, run `npx --yes wrangler@4.164.0 deploy` after `pywrangler sync`, with the same two values in the environment or after `wrangler login`.

The Worker runs on the Workers Free plan: 10 ms of CPU a request and 100,000 requests a day. Module-level code, including a first lint, runs at deploy time and is kept in the memory snapshot, so a request pays only for its own lint.
