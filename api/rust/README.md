# Rust Worker candidate

This TypeScript Worker runs the shared Rust module. The local contract tests
run in workerd with synthetic upstream records and no live provider calls.
Nothing here changes the deployed Worker or its OpenAPI document.

Install the pinned Rust toolchain, the wasm-bindgen CLI version from
`Cargo.lock`, and the repository's Node and pnpm versions. From the repository
root, run:

```sh
pnpm --dir api install --frozen-lockfile
node api/rust/build.mjs
node --test api/rust/wire.test.mjs
```

The build pins the read mapping hash from `MAPPING_SOURCE` and takes the
version from the Cargo CLI package. Requests are bounded before buffering.
A single deadline covers upstream redirects and response reads. Citation
requests use fixed Crossref, DataCite, arXiv, GitHub and OpenAlex endpoints
without following provider redirects. Replay uses the
[v1 capture checks](../../docs/cite.md#replay-a-citation-offline), then renders
with this build of the engine.

URL lint and source fetch check the URL text before each fetch, including
redirects. The Worker does not check the resolved address. Keep hosted global
fetch on the public network with Cloudflare's
[`global_fetch_strictly_public` flag](https://developers.cloudflare.com/workers/configuration/compatibility-flags/#global-fetch-strictly-public).
If the runtime or egress changes, ensure public-only access at connection
time for every hop before exposing these routes. The local workerd tests use
mocked upstreams and do not verify hosted egress.

The candidate supports lint, source fetch, batch validation, rules, OpenAPI
and citation lookup, capture and replay. It keeps Crossref CRediT and optional
OpenAlex evidence separate from citation authors. DataCite can supply name
boundaries for arXiv authors, but arXiv still supplies their names and order.
If DataCite is unavailable, the citation still works. RIS preprints keep
their arXiv URL but do not yet include the separate arXiv note tag.

The Rust Worker does not port the Python-only endpoints or preserve
every legacy input format. `/lint` returns 400 for a known unsupported
filename. `/validate` reports it as a finding and still checks the other
files. `/source` can return the original text and filename hint without
linting it. The existing deployment is unchanged. See
the [cutover checklist](../../docs/rust-preview.md#hosted-api-cutover)
for the supported routes and rollback steps.

Before switching Workers, run the public smoke tests against the preview
and measure representative CPU on the actual plan. Keep the previous
Worker artifact for rollback.
