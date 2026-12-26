# citesync API

The Cloudflare Worker at `https://simonvanlierde.com/citesync/api/v1/` runs the Rust engine compiled to WebAssembly. Its source is in [`rust/`](rust/README.md). The [HTTP API guide](../docs/api.md) describes the endpoints, limits and errors for users. This file covers running, measuring and deploying the Worker.

## Run and test locally

[`rust/README.md`](rust/README.md) lists the toolchain and the build and test commands. To serve the Worker on `http://localhost:8787/citesync/api/v1/`, run `pnpm exec wrangler dev -c rust/wrangler.jsonc` from `api/` after the build. Run `node --test api/public-wire.test.mjs` from the repository root to check the deployed API, or set `CITESYNC_WIRE_API` to another v1 base URL.

## Measure performance

Run `pnpm exec wrangler tail preflight-citesync-api --format json` and send the cases to the preflight Worker's ordinary `workers.dev` URL. Cloudflare does not expose logs for version-specific URLs. Each event records `cpuTime` and `wallTime` in milliseconds. Keep under the rate limit, and record CPU percentiles and errors separately from wall time. The account is on the Workers Free plan, with a 10 ms CPU budget per request and some burst flexibility. Lint of a 55 kB CFF with 400 authors took 25 ms at p50 and 40 ms at p90, so the Worker caps the CITATION.cff bytes in a request at 20 kB. The other routes took at most 2 ms at p90. A local workerd run does not measure plan CPU.

## Deploy

The [api workflow](../.github/workflows/api.yml) runs after a relevant push to `main` or a manual dispatch from `main`. It builds the Worker once and runs the local wire tests in a job without the Cloudflare secrets. The deploy job installs Wrangler afresh and takes only the built files from that job. It deploys to a separate preflight Worker in the same account, with no production routes. The account needs a registered `workers.dev` subdomain. The workflow tests the candidate's version-specific URL before deploying the same build to production.

The release checks add a live Crossref test DOI, replay of the captured response, and three lint requests with a CFF just under the 20 kB cap, and one over it that must get 413. A failed preflight leaves production untouched. After switching, the workflow confirms that the new production version serves all traffic. It then repeats the release checks against the production route.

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
