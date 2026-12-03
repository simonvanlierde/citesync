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
without following provider redirects. Offline replay verifies the mapping
and response digests before using a capture.

The candidate supports lint, source fetch, batch validation, rules, OpenAPI
and citation lookup, capture and replay. It keeps Crossref CRediT and optional
OpenAlex evidence separate from citation authors. DataCite can supply name
boundaries for arXiv authors, but arXiv still supplies their names and order.
If DataCite is unavailable, the citation still works. RIS preprints keep
their arXiv URL but do not yet include the separate arXiv note tag.

Operations outside the candidate OpenAPI still require the deployed v1
service. No existing v1 route has been retired.

Before switching Workers, verify any additional formats against the public
wire fixtures and measure representative CPU on the actual plan. Compare
an approved preview against the deployed contract and retain the previous
Worker artifact for rollback.
