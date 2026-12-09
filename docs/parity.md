# What runs where

The Rust CLI, Wasm Playground and Rust Worker share the metadata engine, but
accept different inputs. The [current HTTP API guide](../api/README.md) lists
the routes that the hosted Worker serves. Routes retired at the switch to Rust
return 404.

| Capability | CLI | Playground | HTTP API |
| --- | --- | --- | --- |
| Generate citation files and templates | `citesync generate FILE` | Use a file or Enter details | Not available |
| Lint individual files or a batch | `citesync lint FILE ...` | Live findings or Validate a batch | `POST /lint` or `POST /validate` |
| Fetch public metadata | `citesync lint-url URL` | Fetch from a URL | `GET /source` or `GET /lint` |
| Compare metadata against a source | `citesync check` | Check consistency in the supplied files | Not available |
| Regenerate managed metadata | `citesync write --dry-run` to preview, `citesync write` to apply | Preview and download replacements | Not available |
| Export one citation | `citesync export FILE --format FORMAT` | Preview or export a citation | Not available |
| Cite a public identifier or handle saved responses | Online lookup, save and offline replay | Online lookup and capture download | `POST /cite` |
| Browse rules or compare fields | `citesync rules` | Browse rules or Find a field | `GET /rules` |

## Bring the same inputs

Use the same filenames and metadata bytes when comparing results. For a project
check, supply the authority, peer files and `citesync.toml` if present. The CLI
finds conventional metadata files in the checkout. The browser only sees files
you select. See the [Playground guide](../playground/README.md) for its supported
formats and the [API guide](../api/README.md) for request limits. The
[OpenAPI description](https://simonvanlierde.com/citesync/api/v1/openapi.json) defines the HTTP requests and responses.

Local browser operations do not upload files. Fetch and online Cite send a
public URL or identifier to the Worker. Don't use a private or signed URL.
The CLI can [replay saved captures](cite.md#replay-a-citation-offline) without
contacting the API.

## What the tests compare

- [CLI project tests](../crates/cli/tests/project.rs) cover authority selection,
  managed writes and path boundaries. [Browser project tests](../playground/rust-project.spec.mjs)
  check local previews against the Rust fixtures.
- [Worker wire tests](../api/rust/wire.test.mjs) exercise HTTP requests with
  mocked providers. [Browser tests](../playground/rust-hosted.spec.mjs) check
  which requests leave the browser.
- [Export goldens](../crates/core/tests/goldens.rs) compare every export format
  and `generate` bundle with checked-in files. DataCite XML is validated against
  the [4.7 schema](../crates/core/tests/datacite_schema.rs) with `xmllint`.
- [CLI citation tests](../crates/cli/tests/cite.rs) verify offline replay against
  the saved response bytes.
