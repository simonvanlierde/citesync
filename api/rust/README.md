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
A single deadline covers all upstream redirects and response reads. Citation
requests use fixed Crossref, DataCite, arXiv and GitHub endpoints.
Provider requests refuse redirects. An offline
replay checks the mapping and response digests before using a capture.

The candidate supports raw and URL lint, source fetch, batch validation,
rule lists, OpenAPI, and DOI, arXiv and public GitHub citation, including capture
and replay. It does not cover optional DataCite name enrichment for arXiv,
OpenAlex evidence or Crossref CRediT attribution. These features and legacy
operations outside the candidate OpenAPI still require the deployed v1 service. Treat these gaps
as cutover blockers until equivalent behavior is verified or a route
change is approved. No existing v1 route has been retired.

Before switching Workers, verify any additional formats against the public
wire fixtures and measure representative CPU on the actual plan. Compare
an approved preview against the deployed contract and retain the previous
Worker artifact for rollback.
